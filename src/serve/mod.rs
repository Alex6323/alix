mod body;
mod catalog;
mod catalog_owner;
mod dto;
mod jobs;
mod jobs_owner;
mod respond;
mod router;
mod routes;
mod study;
mod web_assets;

use std::{collections::HashMap, net::SocketAddr, path::PathBuf, sync::Arc, thread, time::Instant};

use anyhow::{Context, Result, anyhow};
use body::*;
use catalog::*;
use catalog_owner::*;
use dto::*;
use jobs::*;
use jobs_owner::*;
use respond::*;
use router::*;
pub use router::{BodyCap, ROUTES, Route, RouteMethod};
use serde::Deserialize;
use study::*;
use web_assets::*;

pub use crate::assemble::SelectOptions;
use crate::{
    assemble::{self, CardsBuild, SessionBuild},
    config::{
        AiConfig, Audience, Bindings, BrowseBindings, ExamConfig, GenerateDeckConfig, PickerKeys,
    },
    doctor,
    exam_carried::{GradeRequest, RemediationRequest},
    import,
    recent::RecentDecks,
    share,
    store::Store,
    workspace,
};

const MAX_REMOTE_BODY: usize = 256 * 1024;
const MAX_GRADING_BODY: usize = 4 * 1024 * 1024;

/// Every JSON body is read through this, never straight off the socket:
/// `from_reader` keeps reading while a client keeps sending, so one request
/// could grow the server's memory without bound. Generous next to what these
/// routes carry (deck names, a card, a tutor question).
const MAX_JSON_BODY: usize = 256 * 1024;
pub const SYNC_PUSH_BODY_CAP: usize = 64 * 1024 * 1024;
const MAX_ZIP: usize = 50 * 1024 * 1024;

fn sources_policy(with_sources: bool) -> share::SourcesPolicy {
    if with_sources {
        share::SourcesPolicy::Carry
    } else {
        share::SourcesPolicy::Omit
    }
}

fn grading_exam_config(catalog: &CatalogHandle, exam_cfg: &ExamConfig, deck: &str) -> ExamConfig {
    match catalog.resolve_path(deck.to_string()).flatten() {
        Some(path) => exam_cfg
            .clone()
            .for_workspace(&workspace::content_root(&path)),
        None => exam_cfg.clone(),
    }
}

fn grading_request(path: &str, bytes: &[u8]) -> Option<GradingRequest> {
    match path {
        "/api/remote/exam/grading" => GradeRequest::parse(bytes).ok().map(GradingRequest::Grade),
        "/api/remote/exam/grading/remediate" => RemediationRequest::parse(bytes)
            .ok()
            .map(GradingRequest::Remediate),
        _ => None,
    }
}

fn json_body<T: serde::de::DeserializeOwned>(request_body: &CappedBody) -> Option<T> {
    serde_json::from_slice(request_body.bytes()?).ok()
}

fn parse_pulled_revision(value: Option<&str>) -> Option<Option<u64>> {
    let value = value?;
    if value == "none" {
        return Some(None);
    }
    let canonical = value == "0"
        || (value
            .as_bytes()
            .first()
            .is_some_and(|byte| matches!(byte, b'1'..=b'9'))
            && value.as_bytes().iter().all(u8::is_ascii_digit));
    if !canonical {
        return None;
    }
    value
        .parse::<u64>()
        .ok()
        .filter(|revision| *revision < u64::MAX)
        .map(Some)
}

struct SyncPullArchive {
    temp: tempfile::TempDir,
    file: std::fs::File,
    length: u64,
    path: PathBuf,
}

fn build_sync_pull_archive(
    snapshot: &SyncSnapshot,
    name: &str,
) -> std::result::Result<SyncPullArchive, crate::sync::SyncFailure> {
    let temp = tempfile::Builder::new()
        .prefix("alix-sync-pull-")
        .tempdir()
        .map_err(|_| crate::sync::SyncFailure::damaged("cannot create the staging folder"))?;
    let staged = snapshot
        .catalog
        .stage_pull(name, &snapshot.root.root_id, temp.path())?;
    let path = temp.path().join("pull.zip");
    let cannot_build = || crate::sync::SyncFailure::damaged("cannot build the pull archive");
    share::zip_contents_to(&staged.root, &path).map_err(|_| cannot_build())?;
    let file = std::fs::File::open(&path).map_err(|_| cannot_build())?;
    let length = file.metadata().map_err(|_| cannot_build())?.len();
    Ok(SyncPullArchive {
        temp,
        file,
        length,
        path,
    })
}

pub struct ReviewOptions {
    pub keys: Bindings,
    pub picker: PickerKeys,
    pub browse: BrowseBindings,
    pub exam: ExamConfig,
    pub ai: AiConfig,
    pub generate: GenerateDeckConfig,
    pub audience: Audience,
    pub auth: String,
    pub profile: String,
    pub config_files: Vec<PathBuf>,
    pub log_path: Option<PathBuf>,
    pub pair: PairInfo,
    pub tutorial_base: Option<PathBuf>,
    pub cfg: assemble::AssembleConfig,
}

pub struct PairInfo {
    pub url: String,
    pub lan: bool,
}

pub struct Listener {
    socket: std::net::TcpListener,
    local: SocketAddr,
    stop: StopHandle,
}

impl Listener {
    pub fn local_addr(&self) -> SocketAddr {
        self.local
    }

    pub fn stop_handle(&self) -> StopHandle {
        self.stop.clone()
    }
}

pub fn bind(addr: SocketAddr) -> Result<Listener> {
    let socket = std::net::TcpListener::bind(addr).map_err(|e| {
        anyhow!(
            "cannot start the server on {addr}: {e}. Is another alix using this port? try --port"
        )
    })?;
    socket
        .set_nonblocking(true)
        .with_context(|| format!("cannot start the server on {addr}"))?;
    let local = socket
        .local_addr()
        .with_context(|| format!("cannot start the server on {addr}"))?;
    Ok(Listener {
        socket,
        local,
        stop: StopHandle(Arc::new(tokio::sync::watch::channel(false).0)),
    })
}

// Sticky: a stop that lands before the server runs still ends it.
#[derive(Clone)]
pub struct StopHandle(Arc<tokio::sync::watch::Sender<bool>>);

impl StopHandle {
    pub fn stop(&self) {
        self.0.send_replace(true);
    }

    async fn stopped(&self) {
        let mut stopped = self.0.subscribe();
        let _ = stopped.wait_for(|stopped| *stopped).await;
    }

    #[cfg(test)]
    fn is_stopped(&self) -> bool {
        *self.0.borrow()
    }
}

/// Registers before it returns, so a signal that arrives right after the
/// address line still drains the server instead of killing the process.
pub fn stop_on_signals(stop: StopHandle) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("cannot install the shutdown handler")?;
    let mut signals = runtime
        .block_on(async { StopSignals::register() })
        .context("cannot install the shutdown handler")?;
    thread::spawn(move || {
        runtime.block_on(std::future::poll_fn(|cx| signals.poll_any(cx)));
        stop.stop();
    });
    Ok(())
}

#[cfg(unix)]
struct StopSignals(Vec<tokio::signal::unix::Signal>);

#[cfg(unix)]
impl StopSignals {
    fn register() -> std::io::Result<Self> {
        use tokio::signal::unix::{SignalKind, signal};
        Ok(StopSignals(vec![
            signal(SignalKind::interrupt())?,
            signal(SignalKind::terminate())?,
            signal(SignalKind::hangup())?,
        ]))
    }

    fn poll_any(&mut self, cx: &mut std::task::Context<'_>) -> std::task::Poll<()> {
        for signal in &mut self.0 {
            if signal.poll_recv(cx).is_ready() {
                return std::task::Poll::Ready(());
            }
        }
        std::task::Poll::Pending
    }
}

#[cfg(windows)]
struct StopSignals {
    ctrl_c: tokio::signal::windows::CtrlC,
    ctrl_break: tokio::signal::windows::CtrlBreak,
    ctrl_close: tokio::signal::windows::CtrlClose,
    ctrl_logoff: tokio::signal::windows::CtrlLogoff,
    ctrl_shutdown: tokio::signal::windows::CtrlShutdown,
}

#[cfg(windows)]
impl StopSignals {
    fn register() -> std::io::Result<Self> {
        use tokio::signal::windows;
        Ok(StopSignals {
            ctrl_c: windows::ctrl_c()?,
            ctrl_break: windows::ctrl_break()?,
            ctrl_close: windows::ctrl_close()?,
            ctrl_logoff: windows::ctrl_logoff()?,
            ctrl_shutdown: windows::ctrl_shutdown()?,
        })
    }

    fn poll_any(&mut self, cx: &mut std::task::Context<'_>) -> std::task::Poll<()> {
        let received = self.ctrl_c.poll_recv(cx).is_ready()
            || self.ctrl_break.poll_recv(cx).is_ready()
            || self.ctrl_close.poll_recv(cx).is_ready()
            || self.ctrl_logoff.poll_recv(cx).is_ready()
            || self.ctrl_shutdown.poll_recv(cx).is_ready();
        if received {
            std::task::Poll::Ready(())
        } else {
            std::task::Poll::Pending
        }
    }
}

// Owner failure is application failure: a panicked owner trips this, which
// stops the server immediately (an idle server must drain too, not wait for
// a next request) and makes every request answer 503 while draining.
// Per run, never global: parallel in-process test servers stay independent.
#[derive(Clone)]
pub(super) struct OwnerFailure {
    failed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    stop: StopHandle,
}

impl OwnerFailure {
    pub(super) fn new(stop: StopHandle) -> Self {
        OwnerFailure {
            failed: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            stop,
        }
    }

    pub(super) fn trip(&self) {
        self.failed.store(true, std::sync::atomic::Ordering::SeqCst);
        self.stop.stop();
    }

    pub(super) fn tripped(&self) -> bool {
        self.failed.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// Runs an owner loop under panic supervision: a panic trips the failure
/// (draining the server) and is re-raised so the join in `run_review`
/// propagates it to the caller.
pub(super) fn supervised(
    failure: OwnerFailure,
    body: impl FnOnce() + Send + 'static,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        if let Err(panic) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)) {
            failure.trip();
            std::panic::resume_unwind(panic);
        }
    })
}

/// The revision a card-relative mutation echoes back. Missing or malformed
/// is the client's error (400); staleness is decided by the Study owner.
fn echoed_revision(head: &RequestHead) -> Option<u64> {
    head.header("X-Alix-Study-Revision")?.parse().ok()
}

fn library_target(name: String, resolved: Resolved) -> Option<LibraryTarget> {
    match resolved {
        Resolved::One(path) if path.is_file() => Some(LibraryTarget::Deck { name, path }),
        Resolved::One(root) if root.is_dir() && workspace::has_manifest(&root) => {
            let members = workspace::classify_deck_files(&root).ok()?.initialized;
            Some(LibraryTarget::Workspace {
                name,
                root,
                members,
            })
        }
        Resolved::Many { dir, files } if workspace::has_manifest(&dir) => {
            Some(LibraryTarget::Workspace {
                name,
                root: dir,
                members: files,
            })
        }
        Resolved::One(_) | Resolved::Many { .. } | Resolved::Ambiguous | Resolved::Unknown => None,
    }
}

pub fn run_review(
    store: Store,
    recent: RecentDecks,
    decks_root: PathBuf,
    listener: Listener,
    opts: ReviewOptions,
) -> Result<()> {
    serve_review(
        store,
        recent,
        decks_root,
        listener,
        opts,
        ServeHooks::default(),
    )
}

#[derive(Default)]
struct ServeHooks {
    #[cfg(test)]
    blocking_threads: Option<usize>,
    #[cfg(test)]
    gate: Option<Arc<tests::TestGate>>,
}

fn serve_review(
    store: Store,
    recent: RecentDecks,
    decks_root: PathBuf,
    listener: Listener,
    opts: ReviewOptions,
    hooks: ServeHooks,
) -> Result<()> {
    let ReviewOptions {
        keys: bindings,
        picker: picker_keys,
        browse: browse_bindings,
        exam: exam_cfg,
        ai: ai_cfg,
        generate: generate_cfg,
        audience,
        auth,
        profile,
        config_files,
        log_path,
        pair,
        tutorial_base,
        cfg,
    } = opts;
    let ask_cfg = cfg.ask.clone();
    let jobs_cfg = cfg.clone();
    let review_cfg = cfg.review;
    let keys = ReviewKeys::from(&bindings);
    let picker_keys = PickerKeysDto::from(&picker_keys);
    let browse_keys = BrowseKeys::from(&browse_bindings);
    let ask_info = AskInfoDto::from(&ask_cfg);
    let started_at = Instant::now();
    crate::sync::root_id(&decks_root)?;
    let report_root = decks_root.clone();

    let image_keys = ImageKeys::mint()
        .map_err(|error| anyhow!("could not draw the per-launch picture secret: {error}"))?;
    let failure = OwnerFailure::new(listener.stop_handle());
    #[cfg(test)]
    if let Some(gate) = &hooks.gate {
        gate.hold_failure(failure.clone());
    }

    let (study, study_thread) = study::spawn(
        failure.clone(),
        StudyState {
            config: StudyConfig {
                cfg,
                image_keys: image_keys.clone(),
                exam_cfg: exam_cfg.clone(),
                review_cfg,
                audience,
                tutorial_base,
            },
            store,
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
        },
    );

    let (catalog, catalog_thread) = catalog_owner::spawn(
        failure.clone(),
        CatalogState::new(
            CatalogConfig {
                profile: profile.clone(),
                review_cfg,
                image_keys,
            },
            decks_root,
            recent,
        ),
    );

    let remote_exam = jobs_owner::ready_remote_exam(&jobs_cfg);
    let (jobs, jobs_thread) = jobs_owner::spawn(
        failure.clone(),
        JobsState {
            catalog: catalog.clone(),
            config: jobs_cfg,
            audience,
            generating: None,
            sharing: None,
            receiving: None,
            remote_ask: None,
            remote_exam,
            grading: GradingDesk::Idle,
            remote_generate: None,
            preparing: Vec::new(),
            preparing_sequence: crate::time::now_ms(),
        },
    );

    let state = AppState {
        study: study.clone(),
        catalog: catalog.clone(),
        jobs: jobs.clone(),
        failure: failure.clone(),
        shared: Arc::new(Shared {
            audience,
            auth,
            profile: profile.clone(),
            pair,
            keys,
            picker_keys,
            browse_keys,
            ask_info,
            ask_cfg,
            ai_cfg,
            generate_cfg,
            exam_cfg,
            config_files,
            log_path,
            report_root,
            started_at,
        }),
        panics: Arc::new(FirstPanic::default()),
        #[cfg(test)]
        gate: hooks.gate.clone(),
    };

    let panics = Arc::clone(&state.panics);
    let stop = listener.stop_handle();
    let mut runtime = tokio::runtime::Builder::new_multi_thread();
    runtime.worker_threads(2).enable_all();
    #[cfg(test)]
    if let Some(limit) = hooks.blocking_threads {
        runtime.max_blocking_threads(limit);
    }
    #[cfg(not(test))]
    let _ = hooks;
    let served = runtime
        .build()
        .context("cannot start the server runtime")
        .and_then(|runtime| {
            let served = runtime.block_on(async move {
                let socket = tokio::net::TcpListener::from_std(listener.socket)?;
                axum::serve(socket, router(state))
                    .with_graceful_shutdown(async move { stop.stopped().await })
                    .await
            });
            drop(runtime);
            served.context("the server stopped on an error")
        });

    // The runtime is gone, and with it every handler (each held owner
    // handles), so dropping the last handle lets the owner run its final
    // flush and exit. A panic on the owner thread is the application failing,
    // not a condition to absorb: propagate it to the caller's thread.
    drop(study);
    if let Err(panic) = study_thread.join() {
        std::panic::resume_unwind(panic);
    }
    // Jobs before Catalog: the Jobs owner holds a Catalog handle for its
    // landing invalidations, so the Catalog channel only closes once the
    // Jobs thread is gone.
    drop(jobs);
    if let Err(panic) = jobs_thread.join() {
        std::panic::resume_unwind(panic);
    }
    drop(catalog);
    if let Err(panic) = catalog_thread.join() {
        std::panic::resume_unwind(panic);
    }
    if let Some(panic) = panics.take() {
        std::panic::resume_unwind(panic);
    }
    served
}

#[cfg(test)]
mod contract;
#[cfg(test)]
mod tests;
