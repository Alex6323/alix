//! The Study/Progress owner: ADR 0027's one physical owner thread for the
//! active session (review, browse, exam, trace, tutor transcript) and every
//! progress document mutation. HTTP workers parse and resolve, then send one
//! typed command and block on its typed reply; the owner never sees a raw
//! request and workers never see the store.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    thread,
};

use super::{dto::*, jobs::*};
use crate::{
    assemble::{self, AssembleConfig, SelectOptions},
    augment::AugmentCache,
    config::{Audience, ExamConfig, ReviewConfig},
    deck::{self, Deck},
    exam, review,
    session::now_ms,
    store::{self, Store},
    workspace,
};

pub(super) struct StudyConfig {
    pub(super) cfg: AssembleConfig,
    pub(super) image_keys: super::catalog::ImageKeys,
    pub(super) exam_cfg: ExamConfig,
    pub(super) review_cfg: ReviewConfig,
    pub(super) audience: Audience,
    pub(super) tutorial_base: Option<PathBuf>,
}

pub(super) struct StudyState {
    pub(super) config: StudyConfig,
    pub(super) store: Store,
    // Snapshots of swapped-out documents, keyed by store path. The owner is
    // their single writer, so its memory is at least as fresh as disk; the
    // catalog reads these so a briefly parked or replaced progress file
    // cannot resurrect a known deck as new.
    pub(super) retained: HashMap<PathBuf, Arc<Store>>,
    pub(super) store_dirty: bool,
    pub(super) save_error: Option<String>,
    // The instance progress directory's last observed (name, len, mtime)
    // stamp: a cheap stat scan per idle listing detects documents that
    // changed, appeared, or vanished after the store was opened, and any
    // change triggers a flush + tolerant reopen, which both discovers new
    // damage and heals repaired documents. None forces one initial scan.
    pub(super) progress_stamp: Option<u64>,
    pub(super) reviewing: Option<Reviewing>,
    // Monotonic identity of the review transition: bumped whenever the
    // current card can change, checked against every card-relative
    // mutation's echoed header before the mutation applies.
    pub(super) revision: u64,
    // Progress-content version: bumped on every store mutation or
    // replacement, so catalog builds can refuse to coalesce requests
    // carrying different progress states.
    pub(super) writes: u64,
    pub(super) browsing: Option<Browsing>,
    pub(super) examining: Option<Examining>,
    pub(super) tracing: Option<Tracing>,
    pub(super) walking: Option<Walking>,
    // Owned here (not by Jobs yet) because opening an augment session
    // replaces the active store, and the store has exactly one owner.
    pub(super) augmenting: Option<Augmenting>,
}

pub(super) struct StudyProjection {
    pub(super) store: Arc<Store>,
    pub(super) retained: HashMap<PathBuf, Arc<Store>>,
    pub(super) writes: u64,
}

pub(super) enum SessionSnapshot {
    Review(Box<StateDto>),
    Browse(BrowseDto),
}

pub(super) enum SelectedDto {
    Trace(Box<TraceSessionDto>),
    Review(Box<StateDto>),
}

pub(super) enum Feedback<T> {
    Ok(T),
    NoSession,
    Bad,
}

pub(super) enum CreateOutcome {
    Ok(CreateCardResp),
    NoSession,
    Forbidden,
    Invalid,
    MintFailed,
}

pub(super) enum WalkAskOutcome {
    Ok(AskDto),
    NoSession,
    Forbidden,
}

pub(super) enum TutorialOpened {
    NoBase,
    Failed(anyhow::Error),
    Opened(Box<WalkDto>),
}

/// A command that replaces the active progress document: refused whenever
/// the dirty store's flush fails, so an unsaved mutation is never dropped
/// (ADR 0027: no force-discard path); repeating the request retries the
/// flush against the untouched state.
pub(super) enum Transition<T> {
    Done(T),
    Rejected,
    FlushFailed,
}

#[derive(Clone)]
pub(super) enum LibraryTarget {
    Deck {
        name: String,
        path: PathBuf,
    },
    Workspace {
        name: String,
        root: PathBuf,
        members: Vec<PathBuf>,
    },
}

impl LibraryTarget {
    pub(super) fn recent_paths(&self) -> Vec<PathBuf> {
        match self {
            Self::Deck { path, .. } => vec![path.clone()],
            Self::Workspace { root, members, .. } => {
                let mut paths = members.clone();
                paths.push(root.clone());
                paths
            }
        }
    }

    fn name(&self) -> &str {
        match self {
            Self::Deck { name, .. } | Self::Workspace { name, .. } => name,
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Self::Deck { .. } => "deck",
            Self::Workspace { .. } => "workspace",
        }
    }

    fn display_root(&self) -> PathBuf {
        match self {
            Self::Deck { path, .. } => workspace::root_for_deck(path)
                .or_else(|| path.parent().map(Path::to_path_buf))
                .unwrap_or_else(|| path.clone()),
            Self::Workspace { root, .. } => root.clone(),
        }
    }

    fn label(&self, path: &Path) -> String {
        if let Ok(relative) = path.strip_prefix(self.display_root()) {
            if relative.as_os_str().is_empty() {
                return self.name().to_string();
            }
            return relative.to_string_lossy().replace('\\', "/");
        }
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.name().to_string())
    }

    fn labels(&self, paths: &[PathBuf]) -> Vec<String> {
        paths.iter().map(|path| self.label(path)).collect()
    }

    fn covered_store_paths(&self, store_path: &Path) -> Vec<PathBuf> {
        let mut paths = vec![store_path.to_path_buf()];
        let Some(progress_root) = progress_root_for_store(store_path) else {
            return paths;
        };
        let user_files = crate::state::UserFiles::new(
            progress_root
                .parent()
                .and_then(Path::parent)
                .map(Path::to_path_buf)
                .unwrap_or_else(|| self.display_root()),
        );
        let deck_paths: Vec<&PathBuf> = match self {
            Self::Deck { path, .. } => vec![path],
            Self::Workspace { members, .. } => members.iter().collect(),
        };
        paths.extend(deck_paths.into_iter().filter_map(|path| {
            Deck::load(path)
                .ok()
                .and_then(|deck| deck.deck_token)
                .map(|deck_id| user_files.progress_for(&deck_id))
        }));
        paths
    }
}

fn progress_root_for_store(store_path: &Path) -> Option<PathBuf> {
    let progress = if store_path
        .file_name()
        .is_some_and(|name| name == "progress")
    {
        store_path
    } else if store_path
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|name| name == "progress")
    {
        store_path.parent()?
    } else {
        return None;
    };
    progress
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|name| name == ".alix")
        .then(|| progress.to_path_buf())
}

pub(super) enum RemovalOutcome {
    Done(RemovalDto),
    Rejected,
    Busy,
    FlushFailed,
    Failed {
        dto: RemovalFailureDto,
        target_removed: bool,
    },
}

pub(super) enum WalkChoice {
    Single(usize),
    Multiple(Vec<usize>),
}

pub(super) enum WalkChoiceFeedback {
    Single(review::ChoiceFeedback),
    Multiple(review::MultiChoiceFeedback),
}

pub(super) enum TraceSessionGradeReply {
    Dto(Box<TraceSessionDto>),
    NoSession,
    NoDelta,
}

pub(super) enum ImageSource {
    Active(Option<PathBuf>),
    NoActive,
}

pub(super) enum SyncPushReply {
    Accepted {
        revision: u64,
    },
    Conflict {
        desktop_revision: Option<u64>,
        pulled_revision: Option<u64>,
        desktop_writer: Option<crate::store::Writer>,
    },
    Missing,
    Ambiguous,
    Failed(crate::sync::SyncFailure),
}

#[cfg(test)]
static SYNC_OWNER_THREADS: std::sync::Mutex<Vec<(String, thread::ThreadId)>> =
    std::sync::Mutex::new(Vec::new());

#[cfg(test)]
pub(super) fn take_sync_owner_threads(deck_id: &str) -> Vec<thread::ThreadId> {
    let mut all = SYNC_OWNER_THREADS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut matched = Vec::new();
    all.retain(|(owned_deck_id, thread)| {
        if owned_deck_id == deck_id {
            matched.push(*thread);
            false
        } else {
            true
        }
    });
    matched
}

/// A trace-tutor start: a question begins a new exchange only when one was
/// given; a note condenses the transcript unconditionally.
pub(super) enum TraceSessionAskAction {
    Question(Option<String>),
    Note,
}

type Reply<T> = mpsc::Sender<T>;

pub(super) enum StudyCommand {
    State(Reply<SessionSnapshot>),
    Select {
        paths: Vec<PathBuf>,
        opts: SelectOptions,
        reply: Reply<Transition<(SelectedDto, Option<Vec<PathBuf>>)>>,
    },
    Browse {
        paths: Vec<PathBuf>,
        reply: Reply<Transition<BrowseDto>>,
    },
    DeckDrawer {
        path: PathBuf,
        reply: Reply<DeckDrawerDto>,
    },
    Reset {
        name: String,
        paths: Vec<PathBuf>,
        reply: Reply<Transition<ResetDto>>,
    },
    RemovalPreview {
        target: LibraryTarget,
        reply: Reply<Transition<RemovalPreviewDto>>,
    },
    RemoveLibrary {
        target: LibraryTarget,
        reply: Reply<RemovalOutcome>,
    },
    Deselect(Reply<Transition<StateDto>>),
    Grade {
        grade: crate::scheduler::Grade,
        expected: u64,
        reply: Reply<Option<StateDto>>,
    },
    Skip {
        expected: u64,
        reply: Reply<Option<StateDto>>,
    },
    Introduce {
        expected: u64,
        reply: Reply<Option<StateDto>>,
    },
    Restart {
        expected: u64,
        reply: Reply<Option<StateDto>>,
    },
    Check {
        lines: Vec<String>,
        expected: u64,
        reply: Reply<Feedback<review::CheckFeedback>>,
    },
    Choose {
        index: usize,
        card: String,
        expected: u64,
        reply: Reply<Feedback<review::ChoiceFeedback>>,
    },
    ChooseMulti {
        indices: Vec<usize>,
        card: String,
        expected: u64,
        reply: Reply<Feedback<review::MultiChoiceFeedback>>,
    },
    OpenHint {
        card: String,
        expected: u64,
        reply: Reply<bool>,
    },
    MarkConfidence {
        card: String,
        confidence: crate::store::Confidence,
        expected: u64,
        reply: Reply<bool>,
    },
    Remove {
        expected: u64,
        reply: Reply<Option<StateDto>>,
    },
    AskPoll(Reply<Option<AskDto>>),
    AskCreate {
        req: CreateCardReq,
        expected: u64,
        reply: Reply<CreateOutcome>,
    },
    ExamStart {
        path: PathBuf,
        decks_root: PathBuf,
        ask_cfg: crate::config::AskConfig,
        reply: Reply<Transition<Box<ExamDto>>>,
    },
    ExamPoll(Reply<Option<ExamDto>>),
    ExamAnswer {
        text: String,
        goto: Option<usize>,
        reply: Reply<Option<ExamDto>>,
    },
    ExamGrade {
        text: String,
        reply: Reply<Option<ExamDto>>,
    },
    ExamRemediate(Reply<Option<ExamDto>>),
    ExamClose(Reply<Transition<StateDto>>),
    TracePoll(Reply<Option<TraceSessionDto>>),
    TracePredict {
        text: String,
        reply: Reply<Option<TraceSessionDto>>,
    },
    TraceGrade {
        self_delta: Option<crate::trace::Delta>,
        reply: Reply<TraceSessionGradeReply>,
    },
    TraceRestart(Reply<Option<TraceSessionDto>>),
    TraceAsk {
        action: TraceSessionAskAction,
        ask_cfg: crate::config::AskConfig,
        reply: Reply<Option<AskDto>>,
    },
    TraceAskPoll(Reply<Option<AskDto>>),
    TraceLeave(Reply<Transition<StateDto>>),
    WalkOpen {
        path: PathBuf,
        cram: bool,
        reply: Reply<Transition<WalkDto>>,
    },
    TutorialOpen(Reply<TutorialOpened>),
    WalkPoll(Reply<Option<WalkDto>>),
    WalkChoose {
        choice: WalkChoice,
        expected: u64,
        reply: Reply<Feedback<WalkChoiceFeedback>>,
    },
    WalkReveal {
        expected: u64,
        reply: Reply<Option<WalkDto>>,
    },
    WalkGrade {
        grade: crate::scheduler::Grade,
        expected: u64,
        reply: Reply<Feedback<WalkDto>>,
    },
    WalkHint {
        card: String,
        expected: u64,
        reply: Reply<bool>,
    },
    WalkRestart {
        expected: u64,
        reply: Reply<Option<WalkDto>>,
    },
    WalkLeave(Reply<Transition<StateDto>>),
    WalkAsk {
        action: Option<AskAction>,
        personal: bool,
        ask_cfg: crate::config::AskConfig,
        reply: Reply<WalkAskOutcome>,
    },
    WalkAskPoll(Reply<Option<AskDto>>),
    WalkAskCreate {
        req: CreateCardReq,
        reply: Reply<CreateOutcome>,
    },
    TutorStart {
        action: Option<AskAction>,
        ask_cfg: crate::config::AskConfig,
        expected: u64,
        reply: Reply<Option<AskDto>>,
    },
    AugmentOpen {
        name: String,
        files: Vec<PathBuf>,
        workspace_dir: Option<PathBuf>,
        decks_root: PathBuf,
        reply: Reply<Transition<AugmentDto>>,
    },
    AugmentGenerate {
        targets: Option<Vec<(String, Option<String>)>>,
        ai_cfg: crate::config::AiConfig,
        ask_cfg: crate::config::AskConfig,
        reply: Reply<Option<AugmentDto>>,
    },
    AugmentPoll {
        ai_cfg: crate::config::AiConfig,
        ask_cfg: crate::config::AskConfig,
        reply: Reply<Option<AugmentDto>>,
    },
    AugmentRemove {
        target: String,
        topology: Option<String>,
        reply: Reply<Option<AugmentDto>>,
    },
    AugmentClose(Reply<Option<Transition<StateDto>>>),
    ImagePath {
        key: String,
        reply: Reply<ImageSource>,
    },
    StorePath(Reply<PathBuf>),
    Projection(Reply<StudyProjection>),
    SyncPush {
        catalog: crate::sync::SyncCatalog,
        deck_id: String,
        pulled_revision: Option<u64>,
        document: Box<crate::store::ValidatedDeckDocument>,
        reply: Reply<SyncPushReply>,
    },
}

#[derive(Clone)]
pub(super) struct StudyHandle {
    tx: mpsc::Sender<StudyCommand>,
    #[cfg(test)]
    owner_thread: thread::ThreadId,
}

impl StudyHandle {
    fn call<R>(&self, build: impl FnOnce(Reply<R>) -> StudyCommand) -> Option<R> {
        let (tx, rx) = mpsc::channel();
        self.tx.send(build(tx)).ok()?;
        rx.recv().ok()
    }

    pub(super) fn state(&self) -> Option<SessionSnapshot> {
        self.call(StudyCommand::State)
    }
    pub(super) fn select(
        &self,
        paths: Vec<PathBuf>,
        opts: SelectOptions,
    ) -> Option<Transition<(SelectedDto, Option<Vec<PathBuf>>)>> {
        self.call(|reply| StudyCommand::Select { paths, opts, reply })
    }
    pub(super) fn browse(&self, paths: Vec<PathBuf>) -> Option<Transition<BrowseDto>> {
        self.call(|reply| StudyCommand::Browse { paths, reply })
    }
    pub(super) fn deck_drawer(&self, path: PathBuf) -> Option<DeckDrawerDto> {
        self.call(|reply| StudyCommand::DeckDrawer { path, reply })
    }
    pub(super) fn reset(&self, name: String, paths: Vec<PathBuf>) -> Option<Transition<ResetDto>> {
        self.call(|reply| StudyCommand::Reset { name, paths, reply })
    }
    pub(super) fn removal_preview(
        &self,
        target: LibraryTarget,
    ) -> Option<Transition<RemovalPreviewDto>> {
        self.call(|reply| StudyCommand::RemovalPreview { target, reply })
    }
    pub(super) fn remove_library(&self, target: LibraryTarget) -> Option<RemovalOutcome> {
        self.call(|reply| StudyCommand::RemoveLibrary { target, reply })
    }
    pub(super) fn deselect(&self) -> Option<Transition<StateDto>> {
        self.call(StudyCommand::Deselect)
    }
    pub(super) fn grade(
        &self,
        grade: crate::scheduler::Grade,
        expected: u64,
    ) -> Option<Option<StateDto>> {
        self.call(|reply| StudyCommand::Grade {
            grade,
            expected,
            reply,
        })
    }
    pub(super) fn skip(&self, expected: u64) -> Option<Option<StateDto>> {
        self.call(|reply| StudyCommand::Skip { expected, reply })
    }
    pub(super) fn introduce(&self, expected: u64) -> Option<Option<StateDto>> {
        self.call(|reply| StudyCommand::Introduce { expected, reply })
    }
    pub(super) fn restart(&self, expected: u64) -> Option<Option<StateDto>> {
        self.call(|reply| StudyCommand::Restart { expected, reply })
    }
    pub(super) fn check(
        &self,
        lines: Vec<String>,
        expected: u64,
    ) -> Option<Feedback<review::CheckFeedback>> {
        self.call(|reply| StudyCommand::Check {
            lines,
            expected,
            reply,
        })
    }
    pub(super) fn choose(
        &self,
        index: usize,
        card: String,
        expected: u64,
    ) -> Option<Feedback<review::ChoiceFeedback>> {
        self.call(|reply| StudyCommand::Choose {
            index,
            card,
            expected,
            reply,
        })
    }
    pub(super) fn open_hint(&self, card: String, expected: u64) -> Option<bool> {
        self.call(|reply| StudyCommand::OpenHint {
            card,
            expected,
            reply,
        })
    }
    pub(super) fn mark_confidence(
        &self,
        card: String,
        confidence: crate::store::Confidence,
        expected: u64,
    ) -> Option<bool> {
        self.call(|reply| StudyCommand::MarkConfidence {
            card,
            confidence,
            expected,
            reply,
        })
    }
    pub(super) fn choose_multi(
        &self,
        indices: Vec<usize>,
        card: String,
        expected: u64,
    ) -> Option<Feedback<review::MultiChoiceFeedback>> {
        self.call(|reply| StudyCommand::ChooseMulti {
            indices,
            card,
            expected,
            reply,
        })
    }
    pub(super) fn remove(&self, expected: u64) -> Option<Option<StateDto>> {
        self.call(|reply| StudyCommand::Remove { expected, reply })
    }
    pub(super) fn ask_start(
        &self,
        action: Option<AskAction>,
        ask_cfg: crate::config::AskConfig,
        expected: u64,
    ) -> Option<Option<AskDto>> {
        self.call(|reply| StudyCommand::TutorStart {
            action,
            ask_cfg,
            expected,
            reply,
        })
    }
    pub(super) fn augment_open(
        &self,
        name: String,
        files: Vec<PathBuf>,
        workspace_dir: Option<PathBuf>,
        decks_root: PathBuf,
    ) -> Option<Transition<AugmentDto>> {
        self.call(|reply| StudyCommand::AugmentOpen {
            name,
            files,
            workspace_dir,
            decks_root,
            reply,
        })
    }
    pub(super) fn augment_generate(
        &self,
        targets: Option<Vec<(String, Option<String>)>>,
        ai_cfg: crate::config::AiConfig,
        ask_cfg: crate::config::AskConfig,
    ) -> Option<Option<AugmentDto>> {
        self.call(|reply| StudyCommand::AugmentGenerate {
            targets,
            ai_cfg,
            ask_cfg,
            reply,
        })
    }
    pub(super) fn augment_poll(
        &self,
        ai_cfg: crate::config::AiConfig,
        ask_cfg: crate::config::AskConfig,
    ) -> Option<Option<AugmentDto>> {
        self.call(|reply| StudyCommand::AugmentPoll {
            ai_cfg,
            ask_cfg,
            reply,
        })
    }
    pub(super) fn augment_remove(
        &self,
        target: String,
        topology: Option<String>,
    ) -> Option<Option<AugmentDto>> {
        self.call(|reply| StudyCommand::AugmentRemove {
            target,
            topology,
            reply,
        })
    }
    pub(super) fn augment_close(&self) -> Option<Option<Transition<StateDto>>> {
        self.call(StudyCommand::AugmentClose)
    }
    pub(super) fn store_path(&self) -> Option<PathBuf> {
        self.call(StudyCommand::StorePath)
    }
    pub(super) fn ask_poll(&self) -> Option<Option<AskDto>> {
        self.call(StudyCommand::AskPoll)
    }
    pub(super) fn ask_create(&self, req: CreateCardReq, expected: u64) -> Option<CreateOutcome> {
        self.call(|reply| StudyCommand::AskCreate {
            req,
            expected,
            reply,
        })
    }
    pub(super) fn exam_start(
        &self,
        path: PathBuf,
        decks_root: PathBuf,
        ask_cfg: crate::config::AskConfig,
    ) -> Option<Transition<Box<ExamDto>>> {
        self.call(|reply| StudyCommand::ExamStart {
            path,
            decks_root,
            ask_cfg,
            reply,
        })
    }
    pub(super) fn exam_poll(&self) -> Option<Option<ExamDto>> {
        self.call(StudyCommand::ExamPoll)
    }
    pub(super) fn exam_answer(&self, text: String, goto: Option<usize>) -> Option<Option<ExamDto>> {
        self.call(|reply| StudyCommand::ExamAnswer { text, goto, reply })
    }
    pub(super) fn exam_grade(&self, text: String) -> Option<Option<ExamDto>> {
        self.call(|reply| StudyCommand::ExamGrade { text, reply })
    }
    pub(super) fn exam_remediate(&self) -> Option<Option<ExamDto>> {
        self.call(StudyCommand::ExamRemediate)
    }
    pub(super) fn exam_close(&self) -> Option<Transition<StateDto>> {
        self.call(StudyCommand::ExamClose)
    }
    pub(super) fn trace_poll(&self) -> Option<Option<TraceSessionDto>> {
        self.call(StudyCommand::TracePoll)
    }
    pub(super) fn trace_predict(&self, text: String) -> Option<Option<TraceSessionDto>> {
        self.call(|reply| StudyCommand::TracePredict { text, reply })
    }
    pub(super) fn trace_grade(
        &self,
        self_delta: Option<crate::trace::Delta>,
    ) -> Option<TraceSessionGradeReply> {
        self.call(|reply| StudyCommand::TraceGrade { self_delta, reply })
    }
    pub(super) fn trace_restart(&self) -> Option<Option<TraceSessionDto>> {
        self.call(StudyCommand::TraceRestart)
    }
    pub(super) fn trace_ask(
        &self,
        action: TraceSessionAskAction,
        ask_cfg: crate::config::AskConfig,
    ) -> Option<Option<AskDto>> {
        self.call(|reply| StudyCommand::TraceAsk {
            action,
            ask_cfg,
            reply,
        })
    }
    pub(super) fn trace_ask_poll(&self) -> Option<Option<AskDto>> {
        self.call(StudyCommand::TraceAskPoll)
    }
    pub(super) fn trace_leave(&self) -> Option<Transition<StateDto>> {
        self.call(StudyCommand::TraceLeave)
    }
    pub(super) fn walk_open(&self, path: PathBuf, cram: bool) -> Option<Transition<WalkDto>> {
        self.call(|reply| StudyCommand::WalkOpen { path, cram, reply })
    }
    pub(super) fn tutorial_open(&self) -> Option<TutorialOpened> {
        self.call(StudyCommand::TutorialOpen)
    }
    pub(super) fn walk_poll(&self) -> Option<Option<WalkDto>> {
        self.call(StudyCommand::WalkPoll)
    }
    pub(super) fn walk_choose(
        &self,
        choice: WalkChoice,
        expected: u64,
    ) -> Option<Feedback<WalkChoiceFeedback>> {
        self.call(|reply| StudyCommand::WalkChoose {
            choice,
            expected,
            reply,
        })
    }
    pub(super) fn walk_reveal(&self, expected: u64) -> Option<Option<WalkDto>> {
        self.call(|reply| StudyCommand::WalkReveal { expected, reply })
    }
    pub(super) fn walk_grade(
        &self,
        grade: crate::scheduler::Grade,
        expected: u64,
    ) -> Option<Feedback<WalkDto>> {
        self.call(|reply| StudyCommand::WalkGrade {
            grade,
            expected,
            reply,
        })
    }
    pub(super) fn walk_hint(&self, card: String, expected: u64) -> Option<bool> {
        self.call(|reply| StudyCommand::WalkHint {
            card,
            expected,
            reply,
        })
    }
    pub(super) fn walk_restart(&self, expected: u64) -> Option<Option<WalkDto>> {
        self.call(|reply| StudyCommand::WalkRestart { expected, reply })
    }
    pub(super) fn walk_leave(&self) -> Option<Transition<StateDto>> {
        self.call(StudyCommand::WalkLeave)
    }
    pub(super) fn walk_ask(
        &self,
        action: Option<AskAction>,
        personal: bool,
        ask_cfg: crate::config::AskConfig,
    ) -> Option<WalkAskOutcome> {
        self.call(|reply| StudyCommand::WalkAsk {
            action,
            personal,
            ask_cfg,
            reply,
        })
    }
    pub(super) fn walk_ask_poll(&self) -> Option<Option<AskDto>> {
        self.call(StudyCommand::WalkAskPoll)
    }
    pub(super) fn walk_ask_create(&self, req: CreateCardReq) -> Option<CreateOutcome> {
        self.call(|reply| StudyCommand::WalkAskCreate { req, reply })
    }
    pub(super) fn image_path(&self, key: String) -> Option<ImageSource> {
        self.call(|reply| StudyCommand::ImagePath { key, reply })
    }
    pub(super) fn projection(&self) -> Option<StudyProjection> {
        self.call(StudyCommand::Projection)
    }
    pub(super) fn sync_push(
        &self,
        catalog: crate::sync::SyncCatalog,
        deck_id: String,
        pulled_revision: Option<u64>,
        document: crate::store::ValidatedDeckDocument,
    ) -> Option<SyncPushReply> {
        self.call(|reply| StudyCommand::SyncPush {
            catalog,
            deck_id,
            pulled_revision,
            document: Box::new(document),
            reply,
        })
    }
    #[cfg(test)]
    pub(super) fn owner_thread(&self) -> thread::ThreadId {
        self.owner_thread
    }
}

pub(super) fn spawn(
    failure: super::OwnerFailure,
    state: StudyState,
) -> (StudyHandle, thread::JoinHandle<()>) {
    let (tx, rx) = mpsc::channel();
    #[cfg(test)]
    let (owner_tx, owner_rx) = mpsc::sync_channel(1);
    let handle = super::supervised(failure, move || {
        #[cfg(test)]
        let _ = owner_tx.send(thread::current().id());
        run(state, rx);
    });
    #[cfg(test)]
    let owner_thread = owner_rx.recv().expect("the Study owner reports its thread");
    (
        StudyHandle {
            tx,
            #[cfg(test)]
            owner_thread,
        },
        handle,
    )
}

fn run(mut s: StudyState, rx: mpsc::Receiver<StudyCommand>) {
    for cmd in rx {
        s.handle(cmd);
    }
    // Handles are gone (workers drained): one last flush covers any mutation
    // whose own save failed transiently.
    let _ = flush_store(&s.store, &mut s.store_dirty, &mut s.save_error);
}

// Must run before every store replacement and before any command opens a
// store fresh from disk for a mutating operation (reset): a deferred dirty
// store that is replaced or shadowed unflushed silently loses the session.
pub(super) fn flush_store(
    store: &Store,
    dirty: &mut bool,
    save_error: &mut Option<String>,
) -> bool {
    if !*dirty {
        return true;
    }
    match store.save() {
        Ok(()) => {
            *dirty = false;
            *save_error = None;
            true
        }
        Err(e) => {
            eprintln!("warning: could not save progress: {e}");
            *save_error = Some(e.to_string());
            false
        }
    }
}

// Runs on every store mutation: the grade (or exam flag, badge, removal) is
// on disk before its response returns. A failed save lands in `save_error`
// for the state DTO; the transition-time flushes stay as backstops.
pub(super) fn flush_mutation(store: &Store, dirty: &mut bool, save_error: &mut Option<String>) {
    *dirty = true;
    let _ = flush_store(store, dirty, save_error);
}

impl StudyState {
    /// The listing-time health check: repaired or removed damaged documents
    /// heal, and damage arriving after boot reds out, both on the next
    /// listing. Only the idle owner reopens (an active session's store is
    /// never replaced), only when the progress directory's stat stamp
    /// actually moved, and through the same flush + tolerant reopen as
    /// session teardown, so healthy and dirty state keep their
    /// owner-projection guarantees. A quiet directory costs one stat scan
    /// per listing, never a read.
    fn revalidate_progress_view(&mut self) {
        if !self.idle() || !self.store.is_aggregate() {
            return;
        }
        let stamp = crate::store::progress_dir_stamp(self.store.path());
        if self.progress_stamp == Some(stamp) {
            return;
        }
        if !flush_store(&self.store, &mut self.store_dirty, &mut self.save_error) {
            return;
        }
        if let Ok(store) = assemble::store_for(&[], self.config.cfg.instance_store.as_deref()) {
            self.install_store(store);
            self.writes = self.writes.wrapping_add(1);
            self.progress_stamp = Some(crate::store::progress_dir_stamp(self.store.path()));
        }
    }

    fn install_store(&mut self, mut store: Store) {
        store.carry_failed_decks(&self.store);
        let outgoing = std::mem::replace(&mut self.store, store);
        self.retained
            .insert(outgoing.path().to_path_buf(), Arc::new(outgoing));
        let active = self.store.path().to_path_buf();
        self.retained.remove(&active);
    }

    fn review_dto(&self) -> StateDto {
        review_state(
            self.reviewing.as_ref(),
            &self.store,
            self.save_error.as_deref(),
            self.revision,
        )
    }

    fn handle(&mut self, cmd: StudyCommand) {
        match cmd {
            StudyCommand::State(reply) => {
                let snapshot = if let Some(b) = &self.browsing {
                    SessionSnapshot::Browse(browse_payload(Some(b)))
                } else {
                    if let Some(r) = self.reviewing.as_mut() {
                        r.session.poll(&mut self.store, now_ms());
                        self.writes = self.writes.wrapping_add(1);
                    }
                    SessionSnapshot::Review(Box::new(self.review_dto()))
                };
                let _ = reply.send(snapshot);
            }
            StudyCommand::Select { paths, opts, reply } => {
                let _ = reply.send(self.select(paths, opts));
            }
            StudyCommand::Browse { paths, reply } => {
                let _ = reply.send(self.browse(paths));
            }
            StudyCommand::DeckDrawer { path, reply } => {
                let _ = reply.send(self.deck_drawer(path));
            }
            StudyCommand::Reset { name, paths, reply } => {
                let _ = reply.send(self.reset(name, paths));
            }
            StudyCommand::RemovalPreview { target, reply } => {
                let _ = reply.send(self.removal_preview(target));
            }
            StudyCommand::RemoveLibrary { target, reply } => {
                let _ = reply.send(self.remove_library(target));
            }
            StudyCommand::Deselect(reply) => {
                let out = if !flush_store(&self.store, &mut self.store_dirty, &mut self.save_error)
                {
                    Transition::FlushFailed
                } else {
                    self.reviewing = None;
                    self.tracing = None;
                    self.walking = None;
                    self.browsing = None;
                    if let Ok(s) =
                        assemble::store_for(&[], self.config.cfg.instance_store.as_deref())
                    {
                        self.install_store(s);
                        self.writes = self.writes.wrapping_add(1);
                    }
                    self.revision += 1;
                    Transition::Done(self.review_dto())
                };
                let _ = reply.send(out);
            }
            StudyCommand::Grade {
                grade,
                expected,
                reply,
            } => {
                let out = if self.revision != expected {
                    None
                } else {
                    self.grade(grade)
                };
                let _ = reply.send(out);
            }
            StudyCommand::Skip { expected, reply } => {
                let dto = match self.reviewing.as_mut() {
                    _ if self.revision != expected => None,
                    None => None,
                    Some(r) => {
                        r.session.skip(&mut self.store, now_ms());
                        self.writes = self.writes.wrapping_add(1);
                        r.rotate_variant();
                        self.revision += 1;
                        Some(())
                    }
                }
                .map(|()| self.review_dto());
                let _ = reply.send(dto);
            }
            StudyCommand::Introduce { expected, reply } => {
                let dto = match self.reviewing.as_mut() {
                    _ if self.revision != expected => None,
                    None => None,
                    Some(r) => {
                        r.session.introduce_current(&mut self.store, now_ms());
                        flush_mutation(&self.store, &mut self.store_dirty, &mut self.save_error);
                        self.writes = self.writes.wrapping_add(1);
                        r.rotate_variant();
                        self.revision += 1;
                        Some(())
                    }
                }
                .map(|()| self.review_dto());
                let _ = reply.send(dto);
            }
            StudyCommand::Restart { expected, reply } => {
                let dto = match self.reviewing.as_mut() {
                    _ if self.revision != expected => None,
                    None => None,
                    Some(r) => {
                        r.session.restart(&mut self.store, now_ms());
                        self.writes = self.writes.wrapping_add(1);
                        r.rotate_variant();
                        self.revision += 1;
                        Some(())
                    }
                }
                .map(|()| self.review_dto());
                let _ = reply.send(dto);
            }
            StudyCommand::Check {
                lines,
                expected,
                reply,
            } => {
                let out = match self.reviewing.as_ref() {
                    _ if self.revision != expected => Feedback::NoSession,
                    None => Feedback::NoSession,
                    Some(r) => match review::check_typed(&r.session, &lines) {
                        Some(f) => Feedback::Ok(f),
                        None => Feedback::Bad,
                    },
                };
                let _ = reply.send(out);
            }
            StudyCommand::Choose {
                index,
                card,
                expected,
                reply,
            } => {
                let out = match self.reviewing.as_ref() {
                    _ if self.revision != expected => Feedback::NoSession,
                    None => Feedback::NoSession,
                    Some(r) if r.session.current_id().as_deref() != Some(card.as_str()) => {
                        Feedback::NoSession
                    }
                    Some(r) => match review::choose(&r.session, &self.store, &r.augment, index) {
                        Some(f) => Feedback::Ok(f),
                        None => Feedback::Bad,
                    },
                };
                let _ = reply.send(out);
            }
            StudyCommand::ChooseMulti {
                indices,
                card,
                expected,
                reply,
            } => {
                let out = match self.reviewing.as_ref() {
                    _ if self.revision != expected => Feedback::NoSession,
                    None => Feedback::NoSession,
                    Some(r) if r.session.current_id().as_deref() != Some(card.as_str()) => {
                        Feedback::NoSession
                    }
                    Some(r) => {
                        match review::choose_multi(&r.session, &self.store, &r.augment, &indices) {
                            Some(f) => Feedback::Ok(f),
                            None => Feedback::Bad,
                        }
                    }
                };
                let _ = reply.send(out);
            }
            StudyCommand::OpenHint {
                card,
                expected,
                reply,
            } => {
                let opened = self.revision == expected
                    && self
                        .reviewing
                        .as_mut()
                        .is_some_and(|r| r.session.open_hint(&card));
                let _ = reply.send(opened);
            }
            StudyCommand::MarkConfidence {
                card,
                confidence,
                expected,
                reply,
            } => {
                let marked = self.revision == expected
                    && self
                        .reviewing
                        .as_mut()
                        .is_some_and(|r| r.session.mark_confidence(&card, confidence));
                let _ = reply.send(marked);
            }
            StudyCommand::Remove { expected, reply } => {
                let out = if self.revision != expected {
                    None
                } else {
                    self.remove()
                };
                let _ = reply.send(out);
            }
            StudyCommand::TutorStart {
                action,
                ask_cfg,
                expected,
                reply,
            } => {
                let audience = self.config.audience;
                let stale = self.revision != expected;
                let dto = self.reviewing.as_mut().filter(|_| !stale).map(|r| {
                    if let Some(action) = action {
                        r.start_ask(&ask_cfg, audience, action);
                    }
                    r.ask_dto(None, None)
                });
                let _ = reply.send(dto);
            }
            StudyCommand::AugmentOpen {
                name,
                files,
                workspace_dir,
                decks_root,
                reply,
            } => {
                let _ = reply.send(self.augment_open(name, files, workspace_dir, decks_root));
            }
            StudyCommand::AugmentGenerate {
                targets,
                ai_cfg,
                ask_cfg,
                reply,
            } => {
                let dto = self.augmenting.as_mut().map(|aug| {
                    if let Some(targets) = targets {
                        aug.generate_batch(targets, &ai_cfg, &ask_cfg);
                    }
                    aug.dto()
                });
                let _ = reply.send(dto);
            }
            StudyCommand::AugmentPoll {
                ai_cfg,
                ask_cfg,
                reply,
            } => {
                let dto = self.augmenting.as_mut().map(|aug| {
                    aug.poll(&ai_cfg, &ask_cfg);
                    aug.dto()
                });
                let _ = reply.send(dto);
            }
            StudyCommand::AugmentRemove {
                target,
                topology,
                reply,
            } => {
                let dto = self.augmenting.as_mut().map(|aug| {
                    aug.remove(&target, topology.as_deref());
                    aug.dto()
                });
                let _ = reply.send(dto);
            }
            StudyCommand::AugmentClose(reply) => {
                let out = if self.augmenting.is_none() {
                    None
                } else if !flush_store(&self.store, &mut self.store_dirty, &mut self.save_error) {
                    Some(Transition::FlushFailed)
                } else {
                    self.augmenting = None;
                    self.walking = None;
                    if let Ok(s) =
                        assemble::store_for(&[], self.config.cfg.instance_store.as_deref())
                    {
                        self.install_store(s);
                        self.writes = self.writes.wrapping_add(1);
                    }
                    Some(Transition::Done(self.review_dto()))
                };
                let _ = reply.send(out);
            }
            StudyCommand::AskPoll(reply) => {
                let dto = self.reviewing.as_mut().map(|r| {
                    let (status, error) = r.poll_ask();
                    r.ask_dto(status, error)
                });
                let _ = reply.send(dto);
            }
            StudyCommand::AskCreate {
                req,
                expected,
                reply,
            } => {
                let out = if self.revision != expected {
                    CreateOutcome::NoSession
                } else {
                    self.ask_create(req)
                };
                let _ = reply.send(out);
            }
            StudyCommand::ExamStart {
                path,
                decks_root,
                ask_cfg,
                reply,
            } => {
                let _ = reply.send(self.exam_start(path, decks_root, ask_cfg));
            }
            StudyCommand::ExamPoll(reply) => {
                let dto = match self.examining.as_mut() {
                    None => None,
                    Some(ex) => {
                        let retire_after_days =
                            exam::retire_after_days_for(self.config.review_cfg, &ex.deck_path);
                        let poll = ex
                            .sitting
                            .poll(&mut self.store, now_ms(), retire_after_days);
                        ex.settle();
                        if poll.store_mutated {
                            flush_mutation(
                                &self.store,
                                &mut self.store_dirty,
                                &mut self.save_error,
                            );
                            self.writes = self.writes.wrapping_add(1);
                        }
                        Some(exam_dto(ex, &self.store))
                    }
                };
                let _ = reply.send(dto);
            }
            StudyCommand::ExamAnswer { text, goto, reply } => {
                let dto = self.examining.as_mut().map(|ex| {
                    ex.sitting.set_answer(text);
                    if let Some(i) = goto {
                        ex.sitting.goto(i);
                    }
                    ex.save_answers();
                    exam_dto(ex, &self.store)
                });
                let _ = reply.send(dto);
            }
            StudyCommand::ExamGrade { text, reply } => {
                let dto = self.examining.as_mut().map(|ex| {
                    ex.sitting.set_answer(text);
                    ex.save_answers();
                    ex.sitting.submit();
                    exam_dto(ex, &self.store)
                });
                let _ = reply.send(dto);
            }
            StudyCommand::ExamRemediate(reply) => {
                let dto = self.examining.as_mut().map(|ex| {
                    ex.sitting.remediate();
                    exam_dto(ex, &self.store)
                });
                let _ = reply.send(dto);
            }
            StudyCommand::ExamClose(reply) => {
                let out = if !flush_store(&self.store, &mut self.store_dirty, &mut self.save_error)
                {
                    Transition::FlushFailed
                } else {
                    self.end_exam();
                    self.walking = None;
                    if let Ok(s) =
                        assemble::store_for(&[], self.config.cfg.instance_store.as_deref())
                    {
                        self.install_store(s);
                        self.writes = self.writes.wrapping_add(1);
                    }
                    Transition::Done(self.review_dto())
                };
                let _ = reply.send(out);
            }
            StudyCommand::TracePoll(reply) => {
                let dto = self.tracing.as_ref().map(trace_dto);
                let _ = reply.send(dto);
            }
            StudyCommand::TracePredict { text, reply } => {
                let dto = self.tracing.as_mut().map(|w| {
                    w.session.predict(text);
                    trace_dto(w)
                });
                let _ = reply.send(dto);
            }
            StudyCommand::TraceGrade { self_delta, reply } => {
                let out = match self.tracing.as_mut() {
                    None => TraceSessionGradeReply::NoSession,
                    Some(w) => match self_delta {
                        Some(delta) => {
                            w.session.grade(&mut self.store, delta, now_ms());
                            flush_mutation(
                                &self.store,
                                &mut self.store_dirty,
                                &mut self.save_error,
                            );
                            self.writes = self.writes.wrapping_add(1);
                            TraceSessionGradeReply::Dto(Box::new(trace_dto(w)))
                        }
                        None => TraceSessionGradeReply::NoDelta,
                    },
                };
                let _ = reply.send(out);
            }
            StudyCommand::TraceRestart(reply) => {
                let dto = self.tracing.as_mut().map(|w| {
                    w.restart();
                    trace_dto(w)
                });
                let _ = reply.send(dto);
            }
            StudyCommand::TraceAsk {
                action,
                ask_cfg,
                reply,
            } => {
                let audience = self.config.audience;
                let dto = self.tracing.as_mut().map(|w| {
                    match action {
                        TraceSessionAskAction::Question(Some(q)) => {
                            w.start_ask(&ask_cfg, audience, Some(q));
                        }
                        TraceSessionAskAction::Question(None) => {}
                        TraceSessionAskAction::Note => {
                            w.start_ask(&ask_cfg, audience, None);
                        }
                    }
                    w.ask_dto(None, None)
                });
                let _ = reply.send(dto);
            }
            StudyCommand::TraceAskPoll(reply) => {
                let dto = self.tracing.as_mut().map(|w| {
                    let (status, error) = w.poll_ask();
                    w.ask_dto(status, error)
                });
                let _ = reply.send(dto);
            }
            StudyCommand::TraceLeave(reply) => {
                let out = if !flush_store(&self.store, &mut self.store_dirty, &mut self.save_error)
                {
                    Transition::FlushFailed
                } else {
                    self.tracing = None;
                    self.walking = None;
                    if let Ok(s) =
                        assemble::store_for(&[], self.config.cfg.instance_store.as_deref())
                    {
                        self.install_store(s);
                        self.writes = self.writes.wrapping_add(1);
                    }
                    Transition::Done(self.review_dto())
                };
                let _ = reply.send(out);
            }
            StudyCommand::WalkOpen { path, cram, reply } => {
                let _ = reply.send(self.walk_open(path, false, cram));
            }
            StudyCommand::TutorialOpen(reply) => {
                let _ = reply.send(self.tutorial_open());
            }
            StudyCommand::WalkPoll(reply) => {
                let dto = self
                    .walking
                    .as_ref()
                    .map(|w| walk_dto(w, self.revision, self.save_error.as_deref()));
                let _ = reply.send(dto);
            }
            StudyCommand::WalkChoose {
                choice,
                expected,
                reply,
            } => {
                let out = match (self.walking.as_mut(), choice) {
                    (None, _) => Feedback::NoSession,
                    _ if self.revision != expected => Feedback::NoSession,
                    (Some(w), WalkChoice::Single(index)) => match w.session.choose(index) {
                        Some(f) => Feedback::Ok(WalkChoiceFeedback::Single(f)),
                        None => Feedback::Bad,
                    },
                    (Some(w), WalkChoice::Multiple(indices)) => {
                        match w.session.choose_multi(&indices) {
                            Some(f) => Feedback::Ok(WalkChoiceFeedback::Multiple(f)),
                            None => Feedback::Bad,
                        }
                    }
                };
                let _ = reply.send(out);
            }
            StudyCommand::WalkReveal { expected, reply } => {
                let revision = self.revision;
                let dto = self
                    .walking
                    .as_mut()
                    .filter(|_| revision == expected)
                    .map(|w| {
                        w.session.reveal();
                        walk_dto(w, revision, self.save_error.as_deref())
                    });
                let _ = reply.send(dto);
            }
            StudyCommand::WalkGrade {
                grade,
                expected,
                reply,
            } => {
                let out = match self.walking.as_mut() {
                    None => Feedback::NoSession,
                    Some(_) if self.revision != expected => Feedback::NoSession,
                    Some(w) => {
                        if w.session.grade(&mut self.store, grade, now_ms()) {
                            flush_mutation(
                                &self.store,
                                &mut self.store_dirty,
                                &mut self.save_error,
                            );
                            self.writes = self.writes.wrapping_add(1);
                            self.revision += 1;
                            Feedback::Ok(walk_dto(w, self.revision, self.save_error.as_deref()))
                        } else {
                            Feedback::Bad
                        }
                    }
                };
                let _ = reply.send(out);
            }
            StudyCommand::WalkHint {
                card,
                expected,
                reply,
            } => {
                let opened = self.revision == expected
                    && self
                        .walking
                        .as_mut()
                        .is_some_and(|w| w.session.open_hint(&card));
                let _ = reply.send(opened);
            }
            StudyCommand::WalkRestart { expected, reply } => {
                let revision = self.revision;
                let dto = self
                    .walking
                    .as_mut()
                    .filter(|_| revision == expected)
                    .map(|w| {
                        w.restart(&self.store);
                        walk_dto(w, revision + 1, self.save_error.as_deref())
                    });
                if dto.is_some() {
                    self.revision += 1;
                }
                let _ = reply.send(dto);
            }
            StudyCommand::WalkLeave(reply) => {
                let out = if !flush_store(&self.store, &mut self.store_dirty, &mut self.save_error)
                {
                    Transition::FlushFailed
                } else {
                    self.walking = None;
                    if let Ok(s) =
                        assemble::store_for(&[], self.config.cfg.instance_store.as_deref())
                    {
                        self.install_store(s);
                        self.writes = self.writes.wrapping_add(1);
                    }
                    Transition::Done(self.review_dto())
                };
                let _ = reply.send(out);
            }
            StudyCommand::WalkAsk {
                action,
                personal,
                ask_cfg,
                reply,
            } => {
                let audience = self.config.audience;
                let out = match self.walking.as_mut() {
                    None => WalkAskOutcome::NoSession,
                    Some(w) if personal && !w.session.allows_personal_writes() => {
                        WalkAskOutcome::Forbidden
                    }
                    Some(w) => {
                        if let Some(action) = action {
                            w.start_ask(&ask_cfg, audience, action);
                        }
                        WalkAskOutcome::Ok(w.ask_dto(None, None))
                    }
                };
                let _ = reply.send(out);
            }
            StudyCommand::WalkAskCreate { req, reply } => {
                let _ = reply.send(self.walk_ask_create(req));
            }
            StudyCommand::WalkAskPoll(reply) => {
                let dto = self.walking.as_mut().map(|w| {
                    let (status, error) = w.poll_ask();
                    w.ask_dto(status, error)
                });
                let _ = reply.send(dto);
            }
            StudyCommand::ImagePath { key, reply } => {
                let out = if let Some(r) = &self.reviewing {
                    ImageSource::Active(r.images.get(&key).cloned())
                } else if let Some(b) = &self.browsing {
                    ImageSource::Active(b.images.get(&key).cloned())
                } else if let Some(w) = &self.walking {
                    ImageSource::Active(w.images.get(&key).cloned())
                } else {
                    ImageSource::NoActive
                };
                let _ = reply.send(out);
            }
            StudyCommand::StorePath(reply) => {
                let _ = reply.send(self.store.path().to_path_buf());
            }
            StudyCommand::Projection(reply) => {
                self.revalidate_progress_view();
                let _ = reply.send(StudyProjection {
                    store: Arc::new(self.store.clone()),
                    retained: self.retained.clone(),
                    writes: self.writes,
                });
            }
            StudyCommand::SyncPush {
                catalog,
                deck_id,
                pulled_revision,
                document,
                reply,
            } => {
                let out = self.sync_push(catalog, &deck_id, pulled_revision, *document);
                let _ = reply.send(out);
            }
        }
    }

    fn sync_push(
        &mut self,
        catalog: crate::sync::SyncCatalog,
        deck_id: &str,
        pulled_revision: Option<u64>,
        document: crate::store::ValidatedDeckDocument,
    ) -> SyncPushReply {
        #[cfg(test)]
        SYNC_OWNER_THREADS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push((deck_id.to_string(), thread::current().id()));
        if !flush_store(&self.store, &mut self.store_dirty, &mut self.save_error) {
            return SyncPushReply::Failed(crate::sync::SyncFailure::damaged(
                "cannot flush desktop progress",
            ));
        }
        let target = match catalog.deck(deck_id) {
            crate::sync::DeckLookup::One(target) => target,
            crate::sync::DeckLookup::Ambiguous => return SyncPushReply::Ambiguous,
            crate::sync::DeckLookup::Missing => return SyncPushReply::Missing,
        };
        let path = crate::state::UserFiles::new(&target.store_root).progress_for(deck_id);
        match crate::store::sync_push_document(&path, deck_id, pulled_revision, document) {
            Ok(crate::store::SyncPushOutcome::Accepted { revision }) => {
                self.writes = self.writes.wrapping_add(1);
                self.progress_stamp = None;
                SyncPushReply::Accepted { revision }
            }
            Ok(crate::store::SyncPushOutcome::Conflict {
                desktop_revision,
                pulled_revision,
                desktop_writer,
            }) => SyncPushReply::Conflict {
                desktop_revision,
                pulled_revision,
                desktop_writer,
            },
            Err(_) => SyncPushReply::Failed(crate::sync::SyncFailure::damaged(format!(
                "cannot write the progress file of deck {deck_id}"
            ))),
        }
    }

    fn augment_open(
        &mut self,
        name: String,
        files: Vec<PathBuf>,
        workspace_dir: Option<PathBuf>,
        decks_root: PathBuf,
    ) -> Transition<AugmentDto> {
        if !flush_store(&self.store, &mut self.store_dirty, &mut self.save_error) {
            return Transition::FlushFailed;
        }
        let candidate = assemble::store_for(&files, self.config.cfg.instance_store.as_deref()).ok();
        // Stamp before loading: unstamped ids collapse the cache to key 0,
        // orphaning the spend at the first real stamp.
        let Ok(cards) = assemble::stamp_and_load_cards(&files) else {
            return Transition::Rejected;
        };
        let decks: Vec<_> = files
            .iter()
            .filter_map(|path| crate::deck::Deck::load(path).ok())
            .collect();
        let deck_tokens: Vec<String> = decks
            .iter()
            .filter_map(|deck| deck.deck_token.clone())
            .collect();
        let workspace_root = workspace_dir
            .clone()
            .or_else(|| {
                files
                    .first()
                    .map(|path| crate::workspace::content_root(path))
            })
            .unwrap_or(decks_root);
        let Ok(cache) = AugmentCache::open_for_decks(&workspace_root, &decks) else {
            return Transition::Rejected;
        };
        if let Some(s) = candidate {
            self.install_store(s);
            self.writes = self.writes.wrapping_add(1);
        }
        self.walking = None;
        let aug = Augmenting::open(name, cards, deck_tokens, cache, workspace_dir);
        let dto = aug.dto();
        self.augmenting = Some(aug);
        Transition::Done(dto)
    }

    fn select(
        &mut self,
        paths: Vec<PathBuf>,
        opts: SelectOptions,
    ) -> Transition<(SelectedDto, Option<Vec<PathBuf>>)> {
        if !flush_store(&self.store, &mut self.store_dirty, &mut self.save_error) {
            return Transition::FlushFailed;
        }
        let mut candidate =
            match assemble::store_for(&paths, self.config.cfg.instance_store.as_deref()) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("warning: could not open the progress store: {e}");
                    return Transition::Rejected;
                }
            };
        let recorded_paths = paths.clone();
        match assemble::select(paths, &mut candidate, &self.config.cfg, &opts) {
            Ok(assemble::Selected::Trace(wb)) => {
                self.install_store(candidate);
                self.writes = self.writes.wrapping_add(1);
                let w = Tracing::new(wb.session);
                let dto = trace_dto(&w);
                self.tracing = Some(w);
                self.reviewing = None;
                self.walking = None;
                self.end_exam();
                self.augmenting = None;
                self.revision += 1;
                Transition::Done((SelectedDto::Trace(Box::new(dto)), None))
            }
            Ok(assemble::Selected::Review(b)) => {
                self.install_store(candidate);
                self.writes = self.writes.wrapping_add(1);
                let record = (!b.session.is_finished()).then_some(recorded_paths);
                let mut r = Reviewing::new(b, self.config.image_keys.clone());
                // `assemble::select` already saved the store, stamp included.
                r.rotate_variant();
                self.reviewing = Some(r);
                self.tracing = None;
                self.walking = None;
                self.end_exam();
                self.augmenting = None;
                self.revision += 1;
                Transition::Done((SelectedDto::Review(Box::new(self.review_dto())), record))
            }
            Err(e) => {
                eprintln!("warning: could not load the selected decks: {e}");
                Transition::Rejected
            }
        }
    }

    fn browse(&mut self, paths: Vec<PathBuf>) -> Transition<BrowseDto> {
        if !flush_store(&self.store, &mut self.store_dirty, &mut self.save_error) {
            return Transition::FlushFailed;
        }
        let candidate = match assemble::store_for(&paths, self.config.cfg.instance_store.as_deref())
        {
            Ok(s) => s,
            Err(e) => {
                eprintln!("warning: could not open the progress store: {e}");
                return Transition::Rejected;
            }
        };
        match assemble::browse(paths, self.config.cfg.instance_store.as_deref()) {
            Ok(b) => {
                self.install_store(candidate);
                self.writes = self.writes.wrapping_add(1);
                self.browsing = Some(Browsing::new(b, self.config.image_keys.clone()));
                self.reviewing = None;
                self.tracing = None;
                self.walking = None;
                self.end_exam();
                self.augmenting = None;
                self.revision += 1;
                Transition::Done(browse_payload(self.browsing.as_ref()))
            }
            Err(e) => {
                eprintln!("warning: could not load the selected decks: {e}");
                Transition::Rejected
            }
        }
    }

    fn tutorial_open(&mut self) -> TutorialOpened {
        let Some(base) = self.config.tutorial_base.clone() else {
            return TutorialOpened::NoBase;
        };
        match crate::tutorial::materialize(&base) {
            Ok(path) => match self.walk_open(path, true, false) {
                Transition::Done(dto) => TutorialOpened::Opened(Box::new(dto)),
                Transition::Rejected => {
                    TutorialOpened::Failed(anyhow::anyhow!("the tutorial walk was rejected"))
                }
                Transition::FlushFailed => TutorialOpened::Failed(anyhow::anyhow!(
                    "progress could not be flushed before opening the tutorial"
                )),
            },
            Err(e) => TutorialOpened::Failed(e),
        }
    }

    fn walk_open(&mut self, path: PathBuf, tutorial: bool, cram: bool) -> Transition<WalkDto> {
        if !flush_store(&self.store, &mut self.store_dirty, &mut self.save_error) {
            return Transition::FlushFailed;
        }
        let mut candidate = match assemble::store_for(
            std::slice::from_ref(&path),
            self.config.cfg.instance_store.as_deref(),
        ) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("warning: could not open the progress store: {e}");
                return Transition::Rejected;
            }
        };
        match assemble::walk(&path, &mut candidate, &self.config.cfg, now_ms(), cram) {
            Ok(build) => {
                self.install_store(candidate);
                self.writes = self.writes.wrapping_add(1);
                let mut walking = Walking::new(build, self.config.image_keys.clone());
                if tutorial {
                    walking.session.mark_tutorial();
                }
                let dto = walk_dto(&walking, self.revision + 1, self.save_error.as_deref());
                self.walking = Some(walking);
                self.reviewing = None;
                self.tracing = None;
                self.browsing = None;
                self.end_exam();
                self.augmenting = None;
                self.revision += 1;
                Transition::Done(dto)
            }
            Err(e) => {
                eprintln!("warning: could not walk the selected deck: {e:#}");
                Transition::Rejected
            }
        }
    }

    fn deck_drawer(&mut self, path: PathBuf) -> DeckDrawerDto {
        let root = workspace::content_root(&path);
        let Ok(manifest) = workspace::read_manifest(&root.join(workspace::MANIFEST)) else {
            return DeckDrawerDto::default();
        };
        let defaults = manifest.settings;
        match (
            Deck::load_with_defaults(&path, &defaults),
            assemble::store_for(
                std::slice::from_ref(&path),
                self.config.cfg.instance_store.as_deref(),
            ),
        ) {
            (Ok(deck), Ok(s)) => {
                let Ok(augment) = AugmentCache::open_for_deck(&deck) else {
                    return DeckDrawerDto::default();
                };
                let retire_after_days = self
                    .config
                    .review_cfg
                    .for_workspace(&root)
                    .retire_after_days;
                deck_drawer_dto(&augment, &s, &deck, retire_after_days)
            }
            _ => DeckDrawerDto::default(),
        }
    }

    fn removal_preview(&mut self, target: LibraryTarget) -> Transition<RemovalPreviewDto> {
        if !flush_store(&self.store, &mut self.store_dirty, &mut self.save_error) {
            return Transition::FlushFailed;
        }
        let Ok(store) = self.library_store(&target) else {
            return Transition::Rejected;
        };
        let dto = match &target {
            LibraryTarget::Deck { path, .. } => {
                let preview = crate::library::removal_preview(path, &store);
                RemovalPreviewDto {
                    target: target.name().to_string(),
                    kind: target.kind(),
                    decks: 1,
                    cards_with_progress: preview.cards_with_progress,
                    earliest_review_ms: preview.earliest_review_ms,
                    files: target.labels(&preview.files),
                    directories: target.labels(&preview.directories),
                    dependents: preview.dependents,
                }
            }
            LibraryTarget::Workspace { root, .. } => {
                let Ok(preview) = crate::library::workspace_removal_preview(root, &store) else {
                    return Transition::Rejected;
                };
                RemovalPreviewDto {
                    target: target.name().to_string(),
                    kind: target.kind(),
                    decks: preview.decks,
                    cards_with_progress: preview.cards_with_progress,
                    earliest_review_ms: preview.earliest_review_ms,
                    files: target.labels(&preview.files),
                    directories: target.labels(&preview.directories),
                    dependents: preview.dependents,
                }
            }
        };
        Transition::Done(dto)
    }

    fn remove_library(&mut self, target: LibraryTarget) -> RemovalOutcome {
        if !self.idle() {
            return RemovalOutcome::Busy;
        }
        if !flush_store(&self.store, &mut self.store_dirty, &mut self.save_error) {
            return RemovalOutcome::FlushFailed;
        }
        let Ok(store) = self.library_store(&target) else {
            return RemovalOutcome::Rejected;
        };
        let store_path = store.path().to_path_buf();
        let covered_stores = target.covered_store_paths(&store_path);
        let result = match &target {
            LibraryTarget::Deck { path, .. } => {
                crate::library::remove_deck(path, &store).map(|report| RemovalDto {
                    target: target.name().to_string(),
                    kind: target.kind(),
                    removed: target.labels(&report.removed),
                    decks_removed: 1,
                    directory_removed: false,
                    dependents: report.dependents,
                })
            }
            LibraryTarget::Workspace { root, .. } => crate::library::remove_workspace(root, &store)
                .map(|report| RemovalDto {
                    target: target.name().to_string(),
                    kind: target.kind(),
                    removed: target.labels(&report.removed),
                    decks_removed: report.decks_removed,
                    directory_removed: report.root_removed,
                    dependents: report.dependents,
                }),
        };
        match result {
            Ok(dto) => {
                self.finish_library_removal(&covered_stores, &store_path);
                RemovalOutcome::Done(dto)
            }
            Err(error) => {
                eprintln!("warning: library removal failed: {error:#}");
                let Some(failure) = error.downcast_ref::<crate::library::RemovalFailure>() else {
                    return RemovalOutcome::Rejected;
                };
                let dto = RemovalFailureDto {
                    target: target.name().to_string(),
                    error: "removal incomplete",
                    completed: target.labels(&failure.removed),
                    failed: target.label(&failure.failed),
                    recovery: "Run alix doctor to inspect and repair the remaining artifacts.",
                };
                let target_removed = match &target {
                    LibraryTarget::Deck { path, .. } => failure.removed.contains(path),
                    LibraryTarget::Workspace { root, .. } => failure
                        .removed
                        .contains(&crate::workspace::WorkspaceFiles::new(root).manifest()),
                };
                self.finish_library_removal(&covered_stores, &store_path);
                RemovalOutcome::Failed {
                    dto,
                    target_removed,
                }
            }
        }
    }

    fn idle(&self) -> bool {
        self.reviewing.is_none()
            && self.browsing.is_none()
            && self.examining.is_none()
            && self.tracing.is_none()
            && self.walking.is_none()
            && self.augmenting.is_none()
    }

    fn library_store(&self, target: &LibraryTarget) -> anyhow::Result<Store> {
        match target {
            LibraryTarget::Deck { path, .. } => {
                let active = crate::library::removal_preview(path, &self.store)
                    .files
                    .iter()
                    .any(|artifact| artifact == self.store.path());
                if active {
                    Ok(self.store.clone())
                } else {
                    assemble::store_for(
                        std::slice::from_ref(path),
                        self.config.cfg.instance_store.as_deref(),
                    )
                }
            }
            LibraryTarget::Workspace { root, members, .. } => {
                crate::state::open_stores(members, &workspace::store_path(root))
                    .map_err(anyhow::Error::from)
            }
        }
    }

    fn finish_library_removal(&mut self, covered_stores: &[PathBuf], store_path: &Path) {
        if let Ok(store) = assemble::store_for(&[], self.config.cfg.instance_store.as_deref()) {
            self.install_store(store);
        }
        let progress_root = progress_root_for_store(store_path);
        self.retained.retain(|path, _| {
            !covered_stores.contains(path) && progress_root.as_ref() != Some(path)
        });
        self.writes = self.writes.wrapping_add(1);
    }

    fn reset(&mut self, name: String, paths: Vec<PathBuf>) -> Transition<ResetDto> {
        if !flush_store(&self.store, &mut self.store_dirty, &mut self.save_error) {
            return Transition::FlushFailed;
        }
        let Ok(decks) = paths
            .iter()
            .map(Deck::load)
            .collect::<Result<Vec<Deck>, _>>()
        else {
            return Transition::Rejected;
        };
        let Ok(mut scoped) = assemble::store_for(&paths, self.config.cfg.instance_store.as_deref())
        else {
            return Transition::Rejected;
        };
        let Ok(cleared) = crate::library::reset_decks(&mut scoped, decks.iter()) else {
            return Transition::Rejected;
        };
        if let Ok(s) = assemble::store_for(&[], self.config.cfg.instance_store.as_deref()) {
            self.install_store(s);
            self.writes = self.writes.wrapping_add(1);
        }
        self.walking = None;
        // Projections prefer a retained snapshot over disk, so every snapshot
        // covering the store this reset just rewrote must go, or listings
        // keep serving the pre-reset records. A member reset rewrites one
        // document, but a parked WORKSPACE AGGREGATE covers it from the
        // progress directory above it, so both keys are evicted.
        let progress_root = progress_root_for_store(scoped.path());
        self.retained
            .retain(|path, _| path != scoped.path() && progress_root.as_deref() != Some(path));
        Transition::Done(ResetDto {
            deck: name,
            cards_cleared: cleared,
        })
    }

    fn grade(&mut self, grade: crate::scheduler::Grade) -> Option<StateDto> {
        let r = self.reviewing.as_mut()?;
        let now = now_ms();
        r.session.grade(&mut self.store, grade, now);
        if let Some(deck_id) = r
            .files
            .paths
            .keys()
            .next()
            .filter(|id| !id.is_empty())
            .cloned()
        {
            store::record_badges(&mut self.store, &deck_id, r.session.cards(), now);
        }
        flush_mutation(&self.store, &mut self.store_dirty, &mut self.save_error);
        self.writes = self.writes.wrapping_add(1);
        r.rotate_variant();
        self.revision += 1;
        Some(self.review_dto())
    }

    fn remove(&mut self) -> Option<StateDto> {
        let r = self.reviewing.as_mut()?;
        if let Some(deck_id) = r.session.current().map(|card| card.deck_id.to_string())
            && let Err(e) = r.files.check_writable(&deck_id)
        {
            self.save_error = Some(e);
            return Some(self.review_dto());
        }
        let r = self.reviewing.as_mut()?;
        let dropped = r.session.remove_current(&mut self.store, now_ms());
        if let Some(first) = dropped.first() {
            let deck_id = first.deck_id.to_string();
            let line = first.line;
            let region_lines = first.region.as_ref().map(|slot| slot.directive_lines());
            for card in &dropped {
                if let Some(id) = card.id() {
                    self.store.remove(&id);
                }
            }
            flush_mutation(&self.store, &mut self.store_dirty, &mut self.save_error);
            self.writes = self.writes.wrapping_add(1);
            let rewritten = match region_lines {
                Some(lines) => r.files.remove_region_lines(&deck_id, &lines),
                None => r.files.remove_block(&deck_id, line),
            };
            if let Err(e) = rewritten {
                self.save_error = Some(e);
            }
        }
        self.writes = self.writes.wrapping_add(1);
        self.revision += 1;
        Some(self.review_dto())
    }

    fn ask_create(&mut self, req: CreateCardReq) -> CreateOutcome {
        let Some(r) = self.reviewing.as_mut() else {
            return CreateOutcome::NoSession;
        };
        let Some(deck_id) = r
            .session
            .current()
            .map(|card| card.deck_id.to_string())
            .filter(|id| !id.is_empty())
        else {
            return CreateOutcome::NoSession;
        };
        let Some(deck_path) = r.files.paths.get(&deck_id).cloned() else {
            return CreateOutcome::NoSession;
        };
        let Some(topic_id) = r.session.current().and_then(|card| {
            r.topic_ids
                .get(&deck_id)
                .and_then(|ids| ids.get(card.topic))
                .cloned()
                .flatten()
        }) else {
            return CreateOutcome::Invalid;
        };
        // Dedup by content fingerprint, not id: a mint carries a fresh random
        // token, so identical content still collides.
        let deck_fingerprints: std::collections::HashSet<u64> = r
            .session
            .cards()
            .iter()
            .map(|c| c.block_fingerprint)
            .collect();
        self.mint_tutor_card(&deck_path, &deck_id, &topic_id, req, &deck_fingerprints)
    }

    fn walk_ask_create(&mut self, req: CreateCardReq) -> CreateOutcome {
        let Some(w) = self.walking.as_ref() else {
            return CreateOutcome::NoSession;
        };
        if !w.session.allows_personal_writes() {
            return CreateOutcome::Forbidden;
        }
        let Some(topic) = w.session.current().map(|card| card.topic) else {
            return CreateOutcome::NoSession;
        };
        let Some(deck_id) = w.info.deck_token.clone() else {
            return CreateOutcome::NoSession;
        };
        let Some(topic_id) = w.info.topic_ids.get(topic).cloned().flatten() else {
            return CreateOutcome::Invalid;
        };
        let deck_path = w.info.path.clone();
        let deck_fingerprints: std::collections::HashSet<u64> = w
            .session
            .cards()
            .iter()
            .map(|c| c.block_fingerprint)
            .collect();
        self.mint_tutor_card(&deck_path, &deck_id, &topic_id, req, &deck_fingerprints)
    }

    fn mint_tutor_card(
        &mut self,
        deck_path: &Path,
        deck_id: &str,
        topic_id: &str,
        req: CreateCardReq,
        deck_fingerprints: &std::collections::HashSet<u64>,
    ) -> CreateOutcome {
        match store::mint_tutor_card(
            &mut self.store,
            deck_path,
            deck_id,
            topic_id,
            &req.front,
            &req.back,
            deck_fingerprints,
        ) {
            Ok(id) => {
                flush_mutation(&self.store, &mut self.store_dirty, &mut self.save_error);
                self.writes = self.writes.wrapping_add(1);
                CreateOutcome::Ok(CreateCardResp { id })
            }
            Err(
                store::MintError::Duplicate
                | store::MintError::Malformed(_)
                | store::MintError::DuplicatedTopic(_),
            ) => CreateOutcome::Invalid,
            Err(store::MintError::Mint(_) | store::MintError::Deck(_)) => CreateOutcome::MintFailed,
        }
    }

    fn end_exam(&mut self) {
        if let Some(ex) = self.examining.as_mut() {
            ex.settle();
        }
        self.examining = None;
    }

    fn exam_start(
        &mut self,
        path: PathBuf,
        decks_root: PathBuf,
        ask_cfg: crate::config::AskConfig,
    ) -> Transition<Box<ExamDto>> {
        if !flush_store(&self.store, &mut self.store_dirty, &mut self.save_error) {
            return Transition::FlushFailed;
        }
        // Validate against a candidate store; the active store is replaced
        // only once the sitting definitely starts, so every rejection path
        // leaves the current session writing to its own document.
        let Ok(candidate) = assemble::store_for(
            std::slice::from_ref(&path),
            self.config.cfg.instance_store.as_deref(),
        ) else {
            return Transition::Rejected;
        };
        match exam::open_for_exam(&path) {
            Ok(deck)
                if deck.declares_sources()
                    && !deck::is_locked(&deck, Some(decks_root.as_path()), &candidate) =>
            {
                let strictness = deck
                    .settings
                    .exam_strictness
                    .unwrap_or(self.config.exam_cfg.strictness);
                let Some((ideas_path, prepared_path)) = exam::exam_files(&deck) else {
                    return Transition::Rejected;
                };
                let prepared = match exam::Prepared::load(&prepared_path) {
                    Ok(Some(prepared)) => prepared,
                    Ok(None) => return Transition::Rejected,
                    Err(error) => {
                        eprintln!("discarding an unreadable prepared exam: {error:#}");
                        let _ = std::fs::remove_file(&prepared_path);
                        return Transition::Rejected;
                    }
                };
                if !prepared.is_current(&deck) {
                    return Transition::Rejected;
                }
                let (topics, questions, answers) = prepared.against(&deck);
                let ideas = crate::exam_ideas::IdeasDocument::load(&ideas_path)
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                let prepared = prepared.narrowed(&topics, &questions, &answers);
                let start = exam::sitting_start(
                    &deck,
                    &candidate,
                    now_ms(),
                    exam::retire_after_days_for(self.config.review_cfg, &path),
                );
                let sitting = exam::Sitting::from_prepared(
                    &deck,
                    topics,
                    questions,
                    answers,
                    ideas,
                    start,
                    strictness,
                    self.config
                        .exam_cfg
                        .clone()
                        .for_workspace(&workspace::content_root(&path)),
                    ask_cfg,
                );
                let ex = Examining {
                    sitting,
                    deck_path: path,
                    prepared: Some(PreparedFiles {
                        ideas_path,
                        prepared_path,
                        prepared,
                        settled: false,
                    }),
                };
                self.install_store(candidate);
                self.writes = self.writes.wrapping_add(1);
                self.walking = None;
                let dto = exam_dto(&ex, &self.store);
                self.examining = Some(ex);
                Transition::Done(Box::new(dto))
            }
            _ => Transition::Rejected,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn review_fixture(
        dir: &Path,
        depth: crate::depth::Depth,
    ) -> (Reviewing, Store, String, String) {
        let deck_id = "deck-studytest".to_string();
        let card_id = "card-studytest".to_string();
        let deck = dir.join("study.md");
        std::fs::write(&deck, "## question\nanswer\n<!-- id: card-studytest -->\n").unwrap();
        let mut card = crate::card::Card::plain(
            std::sync::Arc::from("study.md"),
            "question".to_string(),
            vec!["answer".to_string()],
            Vec::new(),
            1,
        );
        card.token = Some(std::sync::Arc::from(card_id.as_str()));
        card.deck_id = std::sync::Arc::from(deck_id.as_str());
        let mut store = Store::open(dir.join("progress.json")).unwrap();
        if depth == crate::depth::Depth::Recognize {
            store.get_or_insert(&card_id).introduced_ms = Some(0);
        }
        let session = crate::session::Session::new(
            vec![card],
            &mut store,
            Box::new(crate::scheduler::Fsrs::default()),
            crate::session::SessionOptions {
                depth,
                ..Default::default()
            },
            now_ms(),
        );
        let mut decks = HashMap::new();
        decks.insert(deck_id.clone(), deck.clone());
        let reviewing = Reviewing::new(
            super::super::SessionBuild {
                session,
                label: "study.md".to_string(),
                decks,
                load_warnings: Vec::new(),
                topic_ids: HashMap::from([(deck_id.clone(), vec![Some(deck_id.clone())])]),
                links: HashMap::new(),
                browsable: std::collections::HashSet::new(),
                source_bases: HashMap::new(),
                topology_name: None,
                region_name: None,
                augment: AugmentCache::open(deck.with_extension("generated.json")),
            },
            super::super::catalog::ImageKeys::from_secret([0; 16]),
        );
        (reviewing, store, card_id, deck_id)
    }

    fn study_state_with_review(dir: &Path, depth: crate::depth::Depth) -> (StudyState, String) {
        let (reviewing, store, _card_id, deck_id) = review_fixture(dir, depth);
        let defaults = crate::config::Config::default();
        let store_path = store.path().to_path_buf();
        (
            StudyState {
                config: StudyConfig {
                    image_keys: super::super::catalog::ImageKeys::from_secret([0; 16]),
                    cfg: AssembleConfig {
                        review: defaults.review,
                        ask: defaults.ask,
                        pacing: assemble::Pacing {
                            max_session: 10,
                            new_cards_percent: 30,
                        },
                        instance_store: Some(store_path),
                        profile: None,
                    },
                    exam_cfg: defaults.exam,
                    review_cfg: defaults.review,
                    audience: defaults.serve.audience,
                    tutorial_base: None,
                },
                store,
                retained: HashMap::new(),
                store_dirty: false,
                progress_stamp: None,
                save_error: None,
                reviewing: Some(reviewing),
                revision: 0,
                writes: 0,
                browsing: None,
                examining: None,
                tracing: None,
                walking: None,
                augmenting: None,
            },
            deck_id,
        )
    }

    #[test]
    fn a_closed_owner_returns_transport_failure_not_default_query_values() {
        let (tx, rx) = mpsc::channel();
        drop(rx);
        let handle = StudyHandle {
            tx,
            owner_thread: thread::current().id(),
        };

        assert!(handle.store_path().is_none());
        assert!(handle.exam_remediate().is_none());
    }

    #[test]
    fn sync_commit_runs_once_on_the_study_owner_thread() {
        let dir = tempfile::tempdir().unwrap();
        let deck = dir.path().join("deck.md");
        std::fs::write(
            &deck,
            "---\nformat-version: 1\nid: deck-syncowner\n---\n## q\na\n<!-- id: card-syncowner -->\n",
        )
        .unwrap();
        let defaults = crate::config::Config::default();
        let state = StudyState {
            config: StudyConfig {
                image_keys: super::super::catalog::ImageKeys::from_secret([0; 16]),
                cfg: AssembleConfig {
                    review: defaults.review,
                    ask: defaults.ask,
                    pacing: assemble::Pacing {
                        max_session: 10,
                        new_cards_percent: 30,
                    },
                    instance_store: Some(dir.path().to_path_buf()),
                    profile: None,
                },
                exam_cfg: defaults.exam,
                review_cfg: defaults.review,
                audience: defaults.serve.audience,
                tutorial_base: None,
            },
            store: crate::state::open_aggregate_store(dir.path()).unwrap(),
            retained: HashMap::new(),
            store_dirty: false,
            progress_stamp: None,
            save_error: None,
            reviewing: None,
            revision: 0,
            writes: 0,
            browsing: None,
            examining: None,
            tracing: None,
            walking: None,
            augmenting: None,
        };
        let catalog = crate::sync::SyncCatalog::load(
            dir.path(),
            &crate::recent::RecentDecks::load(dir.path().join(".alix/recent.json")),
            &mut crate::cache::DeckCache::default(),
        )
        .unwrap();
        let body = br#"{"version":1,"deck_id":"deck-syncowner","subject":"deck.md","revision":0,"cards":{},"writer":{"device":"phone","at_ms":7}}"#;
        let document = crate::store::ValidatedDeckDocument::parse(body, "deck-syncowner").unwrap();
        let (tx, rx) = mpsc::channel();
        let (owner_tx, owner_rx) = mpsc::sync_channel(1);
        let owner = thread::spawn(move || {
            owner_tx.send(thread::current().id()).unwrap();
            run(state, rx);
        });
        let handle = StudyHandle {
            tx,
            owner_thread: owner_rx.recv().unwrap(),
        };
        let expected = handle.owner_thread();
        let _ = crate::store::take_sync_commit_threads("deck-syncowner");

        let outcome = handle
            .sync_push(catalog, "deck-syncowner".to_string(), None, document)
            .expect("the owner replies");

        assert!(matches!(outcome, SyncPushReply::Accepted { revision: 1 }));
        assert_eq!(
            vec![expected],
            crate::store::take_sync_commit_threads("deck-syncowner"),
            "the exact progress commit point must run once on the Study owner thread"
        );
        drop(handle);
        owner.join().unwrap();
    }

    #[test]
    fn a_tutor_draft_binds_to_the_topic_of_the_card_it_was_drafted_on() {
        let dir = tempfile::tempdir().unwrap();
        let (mut state, deck_id) = study_state_with_review(dir.path(), crate::depth::Depth::Recall);
        let deck = dir.path().join("study.md");
        std::fs::write(
            &deck,
            format!(
                "---\nid: \"{deck_id}\"\n---\n# A\n<!-- id: topic-a -->\n## qa\na\n<!-- id: card-qa -->\n\
                 # B\n<!-- id: topic-b -->\n## qb\nb\n<!-- id: card-qb -->\n"
            ),
        )
        .unwrap();
        let loaded = crate::deck::Deck::load(&deck).unwrap();
        let drafted_on: Vec<crate::card::Card> = loaded
            .cards
            .iter()
            .filter(|card| card.id().as_deref() == Some("card-qb"))
            .cloned()
            .collect();
        let session = crate::session::Session::new(
            drafted_on,
            &mut state.store,
            Box::new(crate::scheduler::Fsrs::default()),
            crate::session::SessionOptions::default(),
            now_ms(),
        );
        let reviewing = state.reviewing.as_mut().unwrap();
        reviewing.session = session;
        reviewing.topic_ids = HashMap::from([(deck_id.clone(), loaded.topic_ids())]);

        let outcome = state.ask_create(CreateCardReq {
            front: "a new front".to_string(),
            back: vec!["a new back".to_string()],
        });

        assert!(matches!(outcome, CreateOutcome::Ok(_)), "minted");
        let sidecar = std::fs::read_to_string(crate::personal::sidecar_path(&deck)).unwrap();
        assert!(
            sidecar.contains("## a new front\na new back\n<!-- topic: topic-b -->\n"),
            "the draft binds to the drafted-on card's topic:\n{sidecar}"
        );
    }

    #[test]
    fn a_workspace_tutor_draft_uses_the_current_cards_deck_and_topic() {
        let dir = tempfile::tempdir().unwrap();
        let (mut state, first_id) =
            study_state_with_review(dir.path(), crate::depth::Depth::Recall);
        let first_path = dir.path().join("study.md");
        let second_id = "deck-other".to_string();
        let second_path = dir.path().join("other.md");
        let text = |deck: &str, suffix: &str| {
            format!(
                "---\nid: {deck}\n---\n# A\n<!-- id: topic-{suffix}a -->\n## qa\na\n<!-- id: card-{suffix}a -->\n\
                 # B\n<!-- id: topic-{suffix}b -->\n## qb\nb\n<!-- id: card-{suffix}b -->\n"
            )
        };
        std::fs::write(&first_path, text(&first_id, "f")).unwrap();
        std::fs::write(&second_path, text(&second_id, "s")).unwrap();
        let first = crate::deck::Deck::load(&first_path).unwrap();
        let second = crate::deck::Deck::load(&second_path).unwrap();

        let reviewing = state.reviewing.as_mut().unwrap();
        reviewing
            .files
            .paths
            .insert(second_id.clone(), second_path.clone());
        reviewing.topic_ids = HashMap::from([
            (first_id.clone(), first.topic_ids()),
            (second_id.clone(), second.topic_ids()),
        ]);
        let arbitrarily_selected = reviewing.files.paths.keys().next().unwrap().clone();
        let (current_path, current) = if arbitrarily_selected == first_id {
            (&second_path, &second)
        } else {
            (&first_path, &first)
        };
        let current_card = current
            .cards
            .iter()
            .find(|card| card.topic == 1)
            .unwrap()
            .clone();
        let expected_topic = current.topic_ids()[1].clone().unwrap();
        reviewing.session = crate::session::Session::new(
            vec![current_card],
            &mut state.store,
            Box::new(crate::scheduler::Fsrs::default()),
            crate::session::SessionOptions::default(),
            now_ms(),
        );

        let outcome = state.ask_create(CreateCardReq {
            front: "a workspace draft".to_string(),
            back: vec!["its answer".to_string()],
        });

        assert!(matches!(outcome, CreateOutcome::Ok(_)), "minted");
        let current_sidecar = std::fs::read_to_string(crate::personal::sidecar_path(current_path))
            .unwrap_or_default();
        assert!(
            current_sidecar.contains(&format!(
                "## a workspace draft\nits answer\n<!-- topic: {expected_topic} -->\n"
            )),
            "the draft must be written beside the current card and carry its topic; selected {arbitrarily_selected}, current {}:\n{current_sidecar}",
            current.deck_token.as_deref().unwrap_or_default()
        );
    }

    #[test]
    fn tutor_create_rejects_an_exact_copy_of_the_current_span_block() {
        let dir = tempfile::tempdir().unwrap();
        let (mut state, deck_id) = study_state_with_review(dir.path(), crate::depth::Depth::Recall);
        let deck = dir.path().join("study.md");
        let text = "## Complete the sentence\nThe capital is Paris\n<!-- blank: span hidden=\"Paris\" b:a1b2c3 -->\n<!-- id: card-studytest -->\n";
        std::fs::write(&deck, text).unwrap();
        let mut cards = crate::parser::parse_str(&deck_id, text).unwrap();
        for card in &mut cards {
            card.deck_id = std::sync::Arc::from(deck_id.as_str());
        }
        let session = crate::session::Session::new(
            cards,
            &mut state.store,
            Box::new(crate::scheduler::Fsrs::default()),
            crate::session::SessionOptions::default(),
            now_ms(),
        );
        state.reviewing.as_mut().unwrap().session = session;

        let outcome = state.ask_create(CreateCardReq {
            front: "Complete the sentence".to_string(),
            back: vec!["The capital is Paris".to_string()],
        });

        assert!(
            matches!(outcome, CreateOutcome::Invalid),
            "the exact authored cloze block must be rejected as a duplicate"
        );
        assert!(
            !crate::personal::sidecar_path(&deck).exists(),
            "a duplicate must not create a personal file"
        );
    }

    #[test]
    fn a_single_recognition_pass_does_not_earn_the_deck_badge() {
        // Under ADR 0033 the recognize badge means mature-at-recognize, the
        // same bar the other depths always had; one pass is a learning-state
        // schedule far below it. The badge write path itself is exercised
        // through `record_badges`, whose maturity laws live in store tests.
        let dir = tempfile::tempdir().unwrap();
        let (mut state, deck_id) =
            study_state_with_review(dir.path(), crate::depth::Depth::Recognize);
        assert_eq!(
            None,
            state
                .store
                .badge_earned(&deck_id, crate::depth::Depth::Recognize)
        );

        assert!(state.grade(crate::scheduler::Grade::Pass).is_some());

        assert_eq!(
            None,
            state
                .store
                .badge_earned(&deck_id, crate::depth::Depth::Recognize),
            "one pass is not maturity, so it earns no badge"
        );
    }

    #[test]
    fn progress_store_roots_cover_only_the_aggregate_and_its_direct_documents() {
        let user = Path::new("user");
        let progress = user.join(".alix/progress");

        assert_eq!(Some(progress.clone()), progress_root_for_store(&progress));
        assert_eq!(
            Some(progress.clone()),
            progress_root_for_store(&progress.join("deck-example.json"))
        );
        assert_eq!(
            None,
            progress_root_for_store(&user.join("snapshots/deck-example.json"))
        );
        assert_eq!(None, progress_root_for_store(&user.join("progress")));
    }

    #[test]
    fn finishing_removal_drops_only_covered_snapshots_and_their_aggregate() {
        let dir = tempfile::tempdir().unwrap();
        let active_root = dir.path().join("active");
        let removed_root = dir.path().join("removed/.alix/progress");
        let covered = removed_root.join("deck-covered.json");
        let unrelated = dir.path().join("other/.alix/progress/deck-unrelated.json");
        let defaults = crate::config::Config::default();
        let mut state = StudyState {
            config: StudyConfig {
                image_keys: super::super::catalog::ImageKeys::from_secret([0; 16]),
                cfg: AssembleConfig {
                    review: defaults.review,
                    ask: defaults.ask,
                    pacing: assemble::Pacing {
                        max_session: 10,
                        new_cards_percent: 30,
                    },
                    instance_store: Some(active_root.clone()),
                    profile: None,
                },
                exam_cfg: defaults.exam,
                review_cfg: defaults.review,
                audience: defaults.serve.audience,
                tutorial_base: None,
            },
            store: crate::state::open_aggregate_store(&active_root).unwrap(),
            retained: HashMap::new(),
            store_dirty: false,
            progress_stamp: None,
            save_error: None,
            reviewing: None,
            revision: 0,
            writes: 0,
            browsing: None,
            examining: None,
            tracing: None,
            walking: None,
            augmenting: None,
        };
        let snapshot =
            Arc::new(crate::state::open_aggregate_store(&dir.path().join("snapshot")).unwrap());
        state
            .retained
            .insert(covered.clone(), Arc::clone(&snapshot));
        state
            .retained
            .insert(removed_root.clone(), Arc::clone(&snapshot));
        state
            .retained
            .insert(unrelated.clone(), Arc::clone(&snapshot));

        state.finish_library_removal(std::slice::from_ref(&covered), &covered);

        assert!(!state.retained.contains_key(&covered));
        assert!(!state.retained.contains_key(&removed_root));
        assert!(state.retained.contains_key(&unrelated));
    }
}
