use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::{Browsing, Examining, Reviewing, Tracing, Walking, catalog::PictureAddresses};
use crate::{
    answer::{Input, Mode, mode_name},
    augment::AugmentCache,
    config::{AskConfig, Bindings, BrowseBindings, Key, KeyPattern, PickerKeys, Strictness},
    deck::{self, Deck, DeckState},
    depth::{Depth, depth_name},
    doctor, exam,
    inline::{DisplayProjector, InlineRun},
    render::{ContentUnit, exam_text_units},
    review::{self, CardView},
    session::{Cell, now_ms},
    source::Excerpt,
    store::Store,
    trace::{Delta, Phase},
    walk,
};

#[derive(Debug, Serialize)]
pub(super) struct CardDto {
    pub(super) id: Option<String>,
    pub(super) front: String,
    pub(super) front_runs: Vec<InlineRun>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) front_units: Option<Vec<ContentUnit>>,
    pub(super) front_steps: Vec<FrontStepDto>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) hole_steps: Vec<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) topic_context: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) topic_context_runs: Vec<Vec<InlineRun>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) topic_context_units: Vec<ContentUnit>,
    pub(super) back: Vec<String>,
    pub(super) back_runs: Vec<Vec<InlineRun>>,
    pub(super) back_units: Vec<ContentUnit>,
    pub(super) answer_steps: Vec<crate::render::AnswerStep>,
    pub(super) reshaped: bool,
    pub(super) note: Vec<NoteDto>,
    pub(super) hints: Vec<Vec<ContentUnit>>,
    pub(super) images: Vec<ImageDto>,
    pub(super) images_back: Vec<ImageDto>,
    pub(super) citations: Vec<CitationDto>,
    pub(super) crumb: Option<CrumbDto>,
}

#[derive(Debug, Serialize)]
pub(super) struct FrontStepDto {
    pub(super) front: String,
    pub(super) front_runs: Vec<InlineRun>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) front_units: Option<Vec<ContentUnit>>,
    pub(super) rects_revealed: bool,
}

#[derive(Debug, Serialize)]
pub(super) struct NoteDto {
    pub(super) badge: crate::card::Badge,
    pub(super) units: Vec<ContentUnit>,
}

#[derive(Debug, Serialize)]
pub(super) struct CitationDto {
    pub(super) locator: String,
    pub(super) excerpt: Option<ExcerptDto>,
    pub(super) error: Option<String>,
}

#[derive(Debug, Serialize)]
pub(super) struct ImageDto {
    pub(super) src: String,
    pub(super) alt: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) regions: Vec<review::RegionView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) crop: Option<review::CropView>,
}

#[derive(Debug, Serialize)]
pub(super) struct CrumbDto {
    pub(super) regions: Vec<String>,
    pub(super) current: usize,
    pub(super) cells: Vec<Vec<Cell>>,
}

#[derive(Debug, Serialize, Default)]
pub(super) struct DeckDrawerDto {
    pub(super) description: Option<String>,
    pub(super) heatmap: Vec<Cell>,
    pub(super) topologies: Vec<TopologyInfoDto>,
    /// Total cards in the deck. Not derivable from `heatmap.len()`, which counts
    /// only stamped cards.
    pub(super) total: usize,
    /// A nested funnel over `total`: `retired <= graduated <= seen <= total`.
    /// `seen` is any card with a store entry, `graduated` reaches FSRS review
    /// (surfaced to the user as "learned"), `retired` is past the retire cap.
    pub(super) seen: usize,
    pub(super) graduated: usize,
    pub(super) retired: usize,
}

#[derive(Debug, Serialize)]
pub(super) struct TopologyInfoDto {
    pub(super) name: String,
    pub(super) principle: String,
    pub(super) regions: Vec<RegionInfoDto>,
}

#[derive(Debug, Serialize)]
pub(super) struct RegionInfoDto {
    pub(super) name: String,
    pub(super) cells: Vec<Cell>,
}

#[derive(Debug, Serialize)]
pub(super) struct StateDto {
    pub(super) kind: &'static str,
    /// Monotonic identity of the current review transition. Card-relative
    /// mutations echo it in `X-Alix-Study-Revision`; a stale echo is a 409.
    pub(super) study_revision: u64,
    /// No separate `finished` flag: a finished session is just the `done` phase.
    pub(super) phase: &'static str,
    pub(super) card: Option<CardDto>,
    pub(super) choices: Option<Vec<String>>,
    pub(super) choices_multiple: Option<bool>,
    pub(super) choice_runs: Option<Vec<Vec<InlineRun>>>,
    pub(super) keypoints: Option<Vec<String>>,
    pub(super) keypoint_runs: Option<Vec<Vec<InlineRun>>>,
    pub(super) introducing: bool,
    pub(super) topic_first: bool,
    pub(super) mode: &'static str,
    pub(super) depth: &'static str,
    pub(super) input: &'static str,
    pub(super) remaining: u32,
    pub(super) initial: u32,
    pub(super) reviews: u32,
    pub(super) passed: u32,
    pub(super) failed: u32,
    pub(super) introduced: u32,
    pub(super) partial: u32,
    pub(super) can_restart: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) next_due_ms: Option<u64>,
    pub(super) due_left: u32,
    pub(super) new_left: u32,
    pub(super) met_total: u32,
    pub(super) deck_total: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) recognize_gap: Option<crate::session::RecognizeGap>,
    pub(super) label: String,
    /// The sitting's scope, so a client that re-selects this deck can ask for
    /// the same slice instead of silently widening to the whole deck.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) topology: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) region: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) save_error: Option<String>,
    /// Deck-load diagnostics for the open session (a stamped diagram that
    /// did not resolve); absent when there are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) load_warnings: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) track_confidence: bool,
}

#[derive(Debug, Serialize)]
pub(super) struct WalkDto {
    pub(super) kind: &'static str,
    pub(super) phase: &'static str,
    pub(super) card: Option<CardDto>,
    pub(super) choices: Option<Vec<String>>,
    pub(super) choices_multiple: Option<bool>,
    pub(super) choice_runs: Option<Vec<Vec<InlineRun>>>,
    pub(super) topic_first: bool,
    pub(super) mode: &'static str,
    pub(super) input: &'static str,
    pub(super) position: usize,
    pub(super) total: usize,
    pub(super) label: String,
    pub(super) study_revision: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) pick: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) save_error: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) tutorial: bool,
}

#[derive(Debug, Serialize)]
pub(super) struct BrowseDto {
    pub(super) phase: &'static str,
    pub(super) label: String,
    pub(super) cards: Vec<CardDto>,
}

/// A deck inside a workspace stays out of `recent`: reachable only via its
/// workspace.
#[derive(Clone, Debug, Serialize)]
pub(super) struct DeckListDto {
    pub(super) workspaces: Vec<DeckItemDto>,
    pub(super) recent: Vec<DeckItemDto>,
    pub(super) folders: Vec<DeckItemDto>,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct DeckItemDto {
    pub(super) name: String,
    /// STRUCTURAL: whether `name` is a selectable deck row vs a
    /// workspace/folder group; unlike `reviewable*` this never changes with
    /// progress.
    pub(super) selectable: bool,
    pub(super) label: String,
    pub(super) meta: Option<String>,
    pub(super) state: &'static str,
    pub(super) locked: bool,
    pub(super) reviewable: bool,
    pub(super) reviewable_recognize: bool,
    pub(super) can_recognize: bool,
    pub(super) reviewable_recall: bool,
    pub(super) reviewable_reconstruct: bool,
    pub(super) mastered: bool,
    #[serde(flatten)]
    pub(super) exam: ExamRowDto,
    pub(super) is_trace: bool,
    pub(super) examable_now: bool,
    pub(super) examable: bool,
    pub(super) exam_prepared: bool,
    pub(super) recent: bool,
    pub(super) is_workspace: bool,
    pub(super) description: Option<String>,
    pub(super) members: Vec<MemberDto>,
    pub(super) path: Option<String>,
    pub(super) icon: Option<String>,
    pub(super) icon_svg: bool,
    pub(super) has_topology: bool,
    pub(super) badge_depth: Option<&'static str>,
    pub(super) badge_dotted: bool,
    pub(super) new_cards: bool,
    pub(super) crammable: bool,
    pub(super) last_launch: &'static str,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) track_confidence: bool,
    pub(super) deadline: Option<DeadlineDto>,
    /// The latest review, introduced or walked card, or exam sitting behind this row (for a
    /// group row, among its members); null when there is none.
    pub(super) last_activity_ms: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct DeadlineDto {
    pub(super) date: String, // ISO YYYY-MM-DD
    pub(super) days_left: i64,
    pub(super) ready: usize,
    pub(super) total: usize,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct MemberDto {
    pub(super) name: String,
    pub(super) selectable: bool,
    pub(super) label: String,
    pub(super) meta: Option<String>,
    pub(super) state: &'static str,
    pub(super) locked: bool,
    pub(super) reviewable: bool,
    pub(super) reviewable_recognize: bool,
    pub(super) can_recognize: bool,
    pub(super) reviewable_recall: bool,
    pub(super) reviewable_reconstruct: bool,
    pub(super) mastered: bool,
    #[serde(flatten)]
    pub(super) exam: ExamRowDto,
    pub(super) is_trace: bool,
    pub(super) examable_now: bool,
    pub(super) examable: bool,
    pub(super) exam_prepared: bool,
    pub(super) indent: usize,
    pub(super) tree: String,
    pub(super) has_topology: bool,
    pub(super) badge_depth: Option<&'static str>,
    pub(super) badge_dotted: bool,
    pub(super) new_cards: bool,
    pub(super) crammable: bool,
    pub(super) last_launch: &'static str,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) track_confidence: bool,
    pub(super) last_activity_ms: Option<u64>,
}

#[derive(Debug, Serialize)]
pub(super) struct ExchangeDto {
    pub(super) q: String,
    pub(super) a: String,
    pub(super) units: Vec<ContentUnit>,
}

#[derive(Debug, Serialize)]
pub(super) struct AskDto {
    pub(super) transcript: Vec<ExchangeDto>,
    pub(super) thinking: bool,
    pub(super) previous_card: bool,
    pub(super) can_distill: bool,
    pub(super) status: Option<String>,
    pub(super) error: Option<String>,
    pub(super) draft: Option<DraftCardDto>,
}

#[derive(Debug, Clone, Serialize)]
pub(super) struct DraftCardDto {
    pub(super) front: String,
    pub(super) back: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct CreateCardReq {
    pub(super) front: String,
    pub(super) back: Vec<String>,
}

#[derive(Debug, Serialize)]
pub(super) struct CreateCardResp {
    /// The card's identity token: `token`, or a suffixed `token-N`/`token-r`,
    /// the same string the store keys it by.
    pub(super) id: String,
}

/// `model`/`effort` show `"default"` unless `[ask]` pins one; never the model
/// that built the deck.
#[derive(Debug, Serialize)]
pub(super) struct AskInfoDto {
    pub(super) backend: &'static str,
    pub(super) model: String,
    pub(super) effort: String,
}

#[derive(Serialize)]
pub(super) struct HealthDto {
    pub(super) app: &'static str,
    pub(super) profile: String,
}

#[derive(Serialize)]
pub(super) struct VersionDto {
    pub(super) version: &'static str,
    /// Empty when the server was built without a git checkout.
    pub(super) commit: &'static str,
    pub(super) root_id: String,
    /// The launch profile serving this root.
    pub(super) profile: String,
    /// The serving machine's hostname without its domain, null when the
    /// system reports none.
    pub(super) host: Option<String>,
}

pub(super) fn host_label(hostname: &str) -> Option<String> {
    hostname
        .split('.')
        .next()
        .filter(|label| !label.is_empty())
        .map(str::to_string)
}

#[derive(Debug, Serialize)]
pub(super) struct SyncEntriesDto {
    pub(super) root_id: String,
    pub(super) entries: Vec<SyncEntryDto>,
}

#[derive(Debug, Serialize)]
pub(super) struct SyncEntryDto {
    pub(super) name: String,
    pub(super) kind: String,
    pub(super) members: u64,
    pub(super) unpacked_bytes: u64,
    pub(super) fingerprint: String,
    pub(super) left_out: Vec<String>,
}

#[derive(Debug, Serialize)]
pub(super) struct SyncPushDto {
    pub(super) deck_id: String,
    pub(super) revision: u64,
}

#[derive(Debug, Serialize)]
pub(super) struct SyncConflictDto {
    pub(super) deck_id: String,
    pub(super) desktop_revision: Option<u64>,
    pub(super) pulled_revision: Option<u64>,
    pub(super) desktop_writer: Option<crate::store::Writer>,
}

#[derive(Debug, Serialize)]
pub(super) struct SyncRootDto {
    pub(super) root_id: String,
}

#[derive(Debug, Serialize)]
pub(super) struct SyncFailureDto {
    pub(super) class: &'static str,
    pub(super) message: String,
    pub(super) remedy: &'static str,
}

#[derive(Serialize)]
pub(super) struct DoctorDto {
    pub(super) rows: Vec<DoctorRowDto>,
}

#[derive(Serialize)]
pub(super) struct DoctorRowDto {
    pub(super) name: &'static str,
    pub(super) status: &'static str,
    pub(super) detail: String,
    pub(super) remedy: Option<String>,
}

impl From<doctor::Finding> for DoctorRowDto {
    fn from(f: doctor::Finding) -> Self {
        DoctorRowDto {
            name: f.name,
            status: match f.status {
                doctor::Status::Ok => "ok",
                doctor::Status::Warn => "warn",
                doctor::Status::Fail => "fail",
            },
            detail: f.detail,
            remedy: f.remedy,
        }
    }
}

#[derive(Serialize)]
pub(super) struct PairDto {
    pub(super) url: String,
    pub(super) svg: Option<String>,
    pub(super) lan: bool,
}

#[derive(Serialize)]
pub(super) struct ResetDto {
    pub(super) deck: String,
    pub(super) cards_cleared: usize,
}

#[derive(Debug, Serialize)]
pub(super) struct RemovalPreviewDto {
    pub(super) target: String,
    pub(super) kind: &'static str,
    pub(super) decks: usize,
    pub(super) cards_with_progress: usize,
    pub(super) earliest_review_ms: Option<u64>,
    pub(super) files: Vec<String>,
    pub(super) directories: Vec<String>,
    pub(super) dependents: Vec<String>,
}

#[derive(Debug, Serialize)]
pub(super) struct RemovalDto {
    pub(super) target: String,
    pub(super) kind: &'static str,
    pub(super) removed: Vec<String>,
    pub(super) decks_removed: usize,
    pub(super) directory_removed: bool,
    pub(super) dependents: Vec<String>,
}

#[derive(Serialize)]
pub(super) struct RefusalDto {
    pub(super) error: &'static str,
}

#[derive(Debug, Serialize)]
pub(super) struct RemovalFailureDto {
    pub(super) target: String,
    pub(super) error: &'static str,
    pub(super) completed: Vec<String>,
    pub(super) failed: String,
    pub(super) recovery: &'static str,
}

/// Unlike `generate`'s lenient save, a non-parsing upload is rejected outright.
#[derive(Serialize)]
pub(super) struct ImportDto {
    pub(super) deck: String,
    pub(super) cards: usize,
}

impl AskInfoDto {
    pub(super) fn from(cfg: &AskConfig) -> Self {
        let or_default = |s: Option<String>| s.unwrap_or_else(|| "default".to_string());
        let backend = cfg.backend.name();
        Self {
            backend,
            // A pinned model is known up front; otherwise report what the
            // backend itself said it loaded, rather than guessing for it.
            model: or_default(
                crate::backend::resolved_ask_model(cfg)
                    .or_else(|| crate::ask::observed_model(backend)),
            ),
            effort: or_default(crate::backend::resolved_ask_effort(cfg)),
        }
    }
}

#[derive(Debug, Serialize)]
pub(super) struct KeyDto {
    k: String,
    ctrl: bool,
}

pub(super) fn key_dto(p: &KeyPattern) -> KeyDto {
    let k = match p.key {
        Key::Char(' ') => " ".to_string(),
        Key::Char(c) => c.to_string(),
        Key::Enter => "Enter".to_string(),
        Key::Tab => "Tab".to_string(),
        Key::Esc => "Escape".to_string(),
        Key::Backspace => "Backspace".to_string(),
    };
    KeyDto { k, ctrl: p.ctrl }
}

pub(super) fn key_list(list: &[KeyPattern]) -> Vec<KeyDto> {
    list.iter().map(key_dto).collect()
}

#[derive(Debug, Serialize)]
pub(super) struct ReviewKeys {
    reveal: Vec<KeyDto>,
    failed: Vec<KeyDto>,
    partly: Vec<KeyDto>,
    passed: Vec<KeyDto>,
    up: Vec<KeyDto>,
    down: Vec<KeyDto>,
    skip: Vec<KeyDto>,
    remove: Vec<KeyDto>,
    restart: Vec<KeyDto>,
    ask: Vec<KeyDto>,
    context: Vec<KeyDto>,
    hint: Vec<KeyDto>,
    make_note: Vec<KeyDto>,
    make_card: Vec<KeyDto>,
    submit: Vec<KeyDto>,
    cont: Vec<KeyDto>,
    quit: Vec<KeyDto>,
}

impl ReviewKeys {
    pub(super) fn from(b: &Bindings) -> Self {
        Self {
            reveal: key_list(&b.reveal),
            failed: key_list(&b.failed),
            partly: key_list(&b.partly),
            passed: key_list(&b.passed),
            up: key_list(&b.up),
            down: key_list(&b.down),
            skip: key_list(&b.skip),
            remove: key_list(&b.remove),
            restart: key_list(&b.restart),
            ask: key_list(&b.ask),
            context: key_list(&b.context),
            hint: key_list(&b.hint),
            make_note: key_list(&b.make_note),
            make_card: key_list(&b.make_card),
            submit: key_list(&b.submit),
            cont: key_list(&b.cont),
            quit: key_list(&b.quit),
        }
    }
}

#[derive(Debug, Serialize)]
pub(super) struct PickerKeysDto {
    up: Vec<KeyDto>,
    down: Vec<KeyDto>,
    open: Vec<KeyDto>,
    back: Vec<KeyDto>,
    filter: Vec<KeyDto>,
    depth: Vec<KeyDto>,
    recognize: Vec<KeyDto>,
    recall: Vec<KeyDto>,
    reconstruct: Vec<KeyDto>,
    cram: Vec<KeyDto>,
    confidence: Vec<KeyDto>,
    skip_introduction: Vec<KeyDto>,
}

impl PickerKeysDto {
    pub(super) fn from(k: &PickerKeys) -> Self {
        Self {
            up: key_list(&k.up),
            down: key_list(&k.down),
            open: key_list(&k.open),
            back: key_list(&k.back),
            filter: key_list(&k.filter),
            depth: key_list(&k.depth),
            recognize: key_list(&k.recognize),
            recall: key_list(&k.recall),
            reconstruct: key_list(&k.reconstruct),
            cram: key_list(&k.cram),
            confidence: key_list(&k.confidence),
            skip_introduction: key_list(&k.skip_introduction),
        }
    }
}

#[derive(Debug, Serialize)]
pub(super) struct BrowseKeys {
    next: Vec<KeyDto>,
    prev: Vec<KeyDto>,
    quit: Vec<KeyDto>,
}

impl BrowseKeys {
    pub(super) fn from(b: &BrowseBindings) -> Self {
        Self {
            next: key_list(&b.next),
            prev: key_list(&b.prev),
            quit: key_list(&b.quit),
        }
    }
}

#[cfg(test)]
mod key_parity {
    /// The DTOs are hand-written beside the binding structs, so a binding
    /// added to one and forgotten in the other is silent: the config accepts a
    /// key the web client never receives.
    fn assert_every_binding_is_served(bindings_marker: &str, served_marker: &str) {
        // Binding fields are `pub`, DTO fields are private, so the scrape keys
        // on the `name: Type,` shape both share.
        let fields = |source: &str, marker: &str| -> Vec<String> {
            let at = source
                .find(marker)
                .expect("the struct moved or was renamed");
            let body = &source[at..];
            let end = body.find("\n}").expect("the struct closes");
            body[..end]
                .lines()
                .skip(1)
                .map(|line| line.trim().trim_start_matches("pub "))
                .filter(|line| line.ends_with(',') && !line.starts_with("//"))
                .filter_map(|line| line.split_once(": "))
                .map(|(name, _)| name.to_string())
                .collect()
        };
        let bindings = fields(include_str!("../config.rs"), bindings_marker);
        let served = fields(include_str!("dto.rs"), served_marker);

        assert!(bindings.len() > 2, "the scrape found {bindings:?}");
        for name in &bindings {
            assert!(
                served.contains(name),
                "binding `{name}` of {bindings_marker:?} is not served in {served_marker:?}"
            );
        }
        for name in &served {
            assert!(
                bindings.contains(name),
                "{served_marker:?} serves `{name}`, which is not a binding"
            );
        }
    }

    #[test]
    fn every_review_binding_is_served() {
        assert_every_binding_is_served("pub struct Bindings {", "struct ReviewKeys {");
    }

    #[test]
    fn every_browse_binding_is_served() {
        assert_every_binding_is_served("pub struct BrowseBindings {", "struct BrowseKeys {");
    }
}

#[derive(Serialize)]
pub(super) struct ExamDto {
    pub(super) phase: &'static str,
    pub(super) deck: String,
    pub(super) strictness: &'static str,
    pub(super) total: usize,
    pub(super) current: usize,
    pub(super) question: Option<String>,
    pub(super) question_units: Option<Vec<ContentUnit>>,
    pub(super) answer: String,
    pub(super) answer_locked: bool,
    pub(super) on_last: bool,
    pub(super) grades: Vec<ExamGradeDto>,
    pub(super) topics: Vec<ExamTopicDto>,
    pub(super) verdicts: Option<VerdictsDto>,
    pub(super) full: bool,
    pub(super) mastered: bool,
    pub(super) exam_high_mark: Option<String>,
    pub(super) exam_changed: bool,
    pub(super) unsourced_topics: Vec<String>,
    pub(super) gaps: Vec<String>,
    pub(super) can_remediate: bool,
    pub(super) remediated_count: Option<usize>,
    pub(super) unlocks: Vec<String>,
    pub(super) thinking: bool,
    pub(super) error: Option<String>,
    pub(super) elapsed: Option<u64>,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub(super) struct ExamRowDto {
    pub(super) passed_at_ms: Option<u64>,
    pub(super) full_exam_result: Option<VerdictsDto>,
    pub(super) topics: TopicTallyDto,
    pub(super) exam_filter: &'static str,
    pub(super) exam_changed: bool,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub(super) struct TopicTallyDto {
    pub(super) passed: usize,
    pub(super) needs_work: usize,
    pub(super) unexamined: usize,
}

impl From<crate::exam_status::ExamRow> for ExamRowDto {
    fn from(row: crate::exam_status::ExamRow) -> Self {
        Self {
            passed_at_ms: row.passed_at_ms,
            full_exam_result: row.full_exam_result.map(|f| VerdictsDto {
                pass: f.pass,
                partial: f.partial,
                total: f.total,
            }),
            topics: TopicTallyDto {
                passed: row.tally.passed,
                needs_work: row.tally.needs_work,
                unexamined: row.tally.unexamined,
            },
            exam_filter: row.filter.label(),
            exam_changed: row.exam_changed,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
pub(super) struct VerdictsDto {
    pub(super) pass: u32,
    pub(super) partial: u32,
    pub(super) total: u32,
}

#[derive(Serialize)]
pub(super) struct ExamTopicDto {
    pub(super) topic_id: String,
    pub(super) fingerprint: String,
    pub(super) label: String,
    pub(super) cards: Vec<String>,
    pub(super) pass: bool,
    pub(super) verdicts: VerdictsDto,
}

pub(super) struct ExamResultParts {
    pub(super) topics: Vec<ExamTopicDto>,
    pub(super) verdicts: Option<VerdictsDto>,
    pub(super) mastered: bool,
    kept: Vec<usize>,
}

impl ExamResultParts {
    pub(super) fn topic_position(&self, original: usize) -> usize {
        self.kept
            .iter()
            .position(|&at| at == original)
            .unwrap_or(original)
    }
}

pub(super) fn exam_result_parts(s: &exam::Sitting) -> ExamResultParts {
    let Some(result) = s.result() else {
        return ExamResultParts {
            topics: Vec::new(),
            verdicts: None,
            mastered: false,
            kept: Vec::new(),
        };
    };
    let verdicts = |score: exam::TopicScore| VerdictsDto {
        pass: score.pass,
        partial: score.partial,
        total: score.total,
    };
    let count = result.count();
    let mut kept = Vec::new();
    let topics = s
        .topics()
        .iter()
        .enumerate()
        .filter_map(|(at, topic)| {
            let score = result
                .topics
                .get(at)
                .copied()
                .filter(|score| score.total > 0)?;
            kept.push(at);
            Some(ExamTopicDto {
                topic_id: topic.topic_id.clone(),
                fingerprint: topic.fingerprint.clone(),
                label: topic.label.clone(),
                cards: topic.card_ids.clone(),
                pass: score.passed,
                verdicts: verdicts(score),
            })
        })
        .collect();
    ExamResultParts {
        topics,
        verdicts: Some(verdicts(count)),
        mastered: s.full() && count.passed,
        kept,
    }
}

pub(super) fn exam_grades(s: &exam::Sitting, parts: &ExamResultParts) -> Vec<ExamGradeDto> {
    s.result()
        .map(|r| {
            s.questions()
                .iter()
                .zip(s.answers())
                .zip(&r.grades)
                .map(|((q, a), g)| {
                    let mut grade = exam_grade_dto(q, a, g);
                    grade.topic = parts.topic_position(grade.topic);
                    grade
                })
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Serialize)]
pub(super) struct ExamGradeDto {
    pub(super) topic: usize,
    pub(super) shape: &'static str,
    pub(super) mental_model: String,
    pub(super) question: String,
    pub(super) question_units: Vec<ContentUnit>,
    pub(super) points: Vec<String>,
    pub(super) points_units: Vec<Vec<ContentUnit>>,
    pub(super) answer: String,
    pub(super) verdict: &'static str,
    pub(super) feedback: String,
    pub(super) feedback_units: Vec<ContentUnit>,
    pub(super) missed: Vec<String>,
    pub(super) missed_units: Vec<Vec<ContentUnit>>,
}

pub(super) fn exam_grade_dto(
    question: &exam::ExamQuestion,
    answer: &str,
    grade: &exam::AnswerGrade,
) -> ExamGradeDto {
    let each = |texts: &[String]| texts.iter().map(|t| exam_text_units(t)).collect();
    ExamGradeDto {
        topic: question.topic,
        shape: question.shape.label(),
        mental_model: question.mental_model.clone(),
        question: question.prompt.clone(),
        question_units: exam_text_units(&question.prompt),
        points: question.points.clone(),
        points_units: each(&question.points),
        answer: answer.to_string(),
        verdict: grade.verdict.label(),
        feedback: grade.feedback.clone(),
        feedback_units: exam_text_units(&grade.feedback),
        missed: grade.missed.clone(),
        missed_units: each(&grade.missed),
    }
}

pub(super) fn exam_phase_name(phase: &exam::Phase) -> &'static str {
    match phase {
        exam::Phase::Generating => "generating",
        exam::Phase::Answering => "answering",
        exam::Phase::Grading => "grading",
        exam::Phase::Results => "results",
        exam::Phase::Remediating => "remediating",
        exam::Phase::Remediated => "remediated",
    }
}

pub(super) fn strictness_name(s: Strictness) -> &'static str {
    match s {
        Strictness::Strict => "strict",
        Strictness::Balanced => "balanced",
        Strictness::Lenient => "lenient",
    }
}

pub(super) fn exam_dto(ex: &Examining, store: &crate::store::Store) -> ExamDto {
    let s = &ex.sitting;
    let result = s.result();
    let parts = exam_result_parts(s);
    let grades = exam_grades(s, &parts);
    let unlocks = if s.unlocked() {
        deck::dependents(&ex.deck_path)
    } else {
        Vec::new()
    };
    ExamDto {
        phase: exam_phase_name(s.phase()),
        deck: s.subject().to_string(),
        strictness: strictness_name(s.strictness()),
        total: s.total(),
        current: s.current_index(),
        question: s.question().map(|q| q.prompt.clone()),
        question_units: s.question().map(|q| exam_text_units(&q.prompt)),
        answer: s.answer().to_string(),
        answer_locked: s.is_locked(s.current_index()),
        on_last: s.on_last(),
        grades,
        topics: parts.topics,
        verdicts: parts.verdicts,
        full: s.full(),
        mastered: parts.mastered,
        exam_high_mark: result.and_then(|_| {
            crate::exam_status::exam_high_mark(store, s.deck_token(), crate::time::now_ms())
        }),
        exam_changed: result.is_some()
            && crate::exam_status::standing_changed(store, s.deck_token(), s.stamp()),
        unsourced_topics: s.unsourced_topics().to_vec(),
        gaps: s.gaps(),
        can_remediate: s.can_remediate(),
        remediated_count: s.remediated_count(),
        unlocks,
        thinking: s.thinking(),
        error: s.error().map(str::to_string),
        elapsed: s.elapsed_secs(),
    }
}

#[derive(Debug, Deserialize)]
pub(super) struct RemoteCard {
    pub(super) deck_id: String,
    pub(super) card_id: String,
    pub(super) subject: String,
    pub(super) front: String,
    pub(super) back: Vec<String>,
    pub(super) at: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct RemoteTurn {
    pub(super) q: String,
    pub(super) a: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct RemoteAskReq {
    pub(super) card: RemoteCard,
    pub(super) history: Vec<RemoteTurn>,
    pub(super) question: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct RemoteDraftReq {
    pub(super) card: RemoteCard,
    pub(super) history: Vec<RemoteTurn>,
}

#[derive(Debug, Deserialize)]
pub(super) struct RemoteNoteReq {
    pub(super) card: RemoteCard,
    pub(super) history: Vec<RemoteTurn>,
}

#[derive(Debug, Deserialize)]
pub(super) struct RemoteCreateCardReq {
    pub(super) deck_id: String,
    pub(super) card_id: String,
    pub(super) front: String,
    pub(super) back: Vec<String>,
}

#[derive(Debug, Serialize)]
pub(super) struct RemoteCreateCardResp {
    pub(super) id: String,
    /// The stamped block the desktop appended, for the phone to append unchanged.
    pub(super) block: String,
}

#[derive(Debug, Serialize)]
pub(super) struct RemoteAskDto {
    pub(super) thinking: bool,
    pub(super) card_only: bool,
    pub(super) status: Option<String>,
    pub(super) answer: Option<String>,
    pub(super) units: Vec<ContentUnit>,
    pub(super) draft: Option<DraftCardDto>,
    /// An empty vec is a valid settled result ("nothing to save"), not an error.
    pub(super) note: Option<Vec<String>>,
    pub(super) error: Option<String>,
    pub(super) elapsed: Option<u64>,
}

#[derive(Serialize)]
pub(super) struct PreparingDto {
    pub(super) deck: String,
    pub(super) state: &'static str,
    pub(super) elapsed: u64,
    pub(super) estimate: Option<&'static str>,
    pub(super) error: Option<String>,
}

#[derive(Serialize)]
pub(super) struct PreparingJobsDto {
    pub(super) sequence: u64,
    pub(super) jobs: Vec<PreparingDto>,
}

#[derive(Serialize)]
pub(super) struct RemoteExamDto {
    pub(super) sitting: Option<String>,
    pub(super) phase: &'static str,
    pub(super) deck: String,
    pub(super) unknown_cards: Vec<String>,
    pub(super) thinking: bool,
    pub(super) elapsed: Option<u64>,
    pub(super) error: Option<String>,
    pub(super) estimate: Option<&'static str>,
}

#[derive(Serialize)]
pub(super) struct CarriedReplyDto {
    pub(super) exam: crate::exam_carried::CarriedExam,
    pub(super) questions_units: Vec<Vec<ContentUnit>>,
}

#[derive(Serialize)]
pub(super) struct RemoteGenerateDto {
    pub(super) phase: &'static str,
    pub(super) deck: Option<String>,
    pub(super) filename: Option<String>,
    /// Unlike `GenerateDto`, a parse failure here doesn't flip `phase` to
    /// `error`: nothing is saved either way.
    pub(super) cards: Option<usize>,
    pub(super) elapsed: Option<u64>,
    pub(super) error: Option<String>,
}

#[derive(Serialize)]
pub(super) struct AugmentDto {
    pub(super) deck: String,
    pub(super) cards: usize,
    pub(super) rows: Vec<AugmentRowDto>,
    pub(super) busy: Option<&'static str>,
    pub(super) elapsed: Option<u64>,
    pub(super) error: Option<String>,
    pub(super) queued: Vec<&'static str>,
    pub(super) done: Vec<&'static str>,
    /// Partial-failure safe: one target's error doesn't stop the rest.
    pub(super) failed: Vec<FailedTargetDto>,
}

#[derive(Debug, Clone, Serialize)]
pub(super) struct FailedTargetDto {
    pub(super) target: &'static str,
    pub(super) error: String,
}

#[derive(Serialize)]
pub(super) struct AugmentRowDto {
    pub(super) kind: &'static str,
    pub(super) label: &'static str,
    pub(super) covered: usize,
    pub(super) eligible: usize,
    pub(super) items: Vec<String>,
    pub(super) busy: bool,
}

#[derive(Serialize)]
pub(super) struct GenerateDto {
    pub(super) phase: &'static str,
    pub(super) deck: Option<String>,
    pub(super) cards: Option<usize>,
    pub(super) elapsed: Option<u64>,
    pub(super) error: Option<String>,
}

#[derive(Serialize)]
pub(super) struct ShareDto {
    pub(super) phase: &'static str,
    pub(super) code: Option<String>,
    pub(super) elapsed: Option<u64>,
    pub(super) error: Option<String>,
    pub(super) sources_omitted: usize,
}

#[derive(Serialize)]
pub(super) struct ReceiveDto {
    pub(super) phase: &'static str,
    pub(super) landed: Option<String>,
    pub(super) stripped: Vec<String>,
    pub(super) elapsed: Option<u64>,
    pub(super) error: Option<String>,
}

#[derive(Serialize)]
pub(super) struct HopDto {
    pub(super) prompt: String,
    pub(super) delta: Option<&'static str>,
    pub(super) current: bool,
}

#[derive(Debug, Serialize)]
pub(super) struct ExcerptDto {
    pub(super) path: String,
    pub(super) lines: Vec<LineDto>,
    pub(super) truncated: bool,
    pub(super) prose: bool,
}

#[derive(Debug, Serialize)]
pub(super) struct LineDto {
    pub(super) n: usize,
    pub(super) text: String,
}

#[derive(Serialize)]
pub(super) struct SummaryDto {
    pub(super) passed: usize,
    pub(super) partly: usize,
    pub(super) failed: usize,
    pub(super) weak: Vec<usize>,
    pub(super) total: usize,
}

#[derive(Serialize)]
pub(super) struct TraceSessionDto {
    pub(super) kind: &'static str,
    pub(super) phase: &'static str,
    pub(super) description: String,
    pub(super) description_runs: Vec<InlineRun>,
    pub(super) total: usize,
    pub(super) current: usize,
    pub(super) path: Vec<HopDto>,
    pub(super) prompt: Option<String>,
    pub(super) prompt_runs: Option<Vec<InlineRun>>,
    pub(super) givens: Vec<String>,
    pub(super) given_runs: Vec<Vec<InlineRun>>,
    pub(super) locator: Option<String>,
    pub(super) prediction: Option<String>,
    pub(super) excerpt: Option<ExcerptDto>,
    pub(super) excerpt_error: Option<String>,
    pub(super) points: Vec<String>,
    pub(super) point_runs: Vec<Vec<InlineRun>>,
    pub(super) note: Option<String>,
    pub(super) note_runs: Option<Vec<InlineRun>>,
    pub(super) summary: Option<SummaryDto>,
}

pub(super) fn trace_phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Predict => "predict",
        Phase::Reveal => "reveal",
        Phase::Done => "done",
    }
}

pub(super) fn delta_name(delta: Delta) -> &'static str {
    match delta {
        Delta::Passed => "passed",
        Delta::Partial => "partly",
        Delta::Failed => "failed",
    }
}

pub(super) fn excerpt_dto(excerpt: &Excerpt) -> ExcerptDto {
    ExcerptDto {
        path: excerpt.path.display().to_string(),
        lines: excerpt
            .lines
            .iter()
            .map(|(n, text)| LineDto {
                n: *n,
                text: text.clone(),
            })
            .collect(),
        truncated: excerpt.truncated,
        prose: excerpt.is_prose(),
    }
}

pub(super) fn trace_dto(w: &Tracing) -> TraceSessionDto {
    let session = &w.session;
    let trace = session.trace();
    let phase = session.phase();
    let on_a_hop = matches!(phase, Phase::Predict | Phase::Reveal);
    let mut projector = DisplayProjector::default();

    let path = trace
        .checkpoints
        .iter()
        .enumerate()
        .map(|(i, c)| HopDto {
            prompt: c.prompt.clone(),
            delta: session.delta(i).map(delta_name),
            current: on_a_hop && i == session.current_index(),
        })
        .collect();

    let mut dto = TraceSessionDto {
        kind: "trace",
        phase: trace_phase_name(phase),
        description: trace.description.clone(),
        description_runs: projector.project(&trace.description),
        total: session.total(),
        current: session.current_index() + 1,
        path,
        prompt: None,
        prompt_runs: None,
        givens: Vec::new(),
        given_runs: Vec::new(),
        locator: None,
        prediction: None,
        excerpt: None,
        excerpt_error: None,
        points: Vec::new(),
        point_runs: Vec::new(),
        note: None,
        note_runs: None,
        summary: None,
    };

    match phase {
        Phase::Predict => {
            if let Some(c) = session.checkpoint() {
                dto.prompt = Some(c.prompt.clone());
                dto.prompt_runs = Some(projector.project(&c.prompt));
                dto.givens = c.givens.clone();
                dto.given_runs = c
                    .givens
                    .iter()
                    .map(|given| projector.project(given))
                    .collect();
                dto.locator = c.locator.as_ref().map(ToString::to_string);
            }
        }
        Phase::Reveal => {
            if let Some(c) = session.checkpoint() {
                dto.prompt = Some(c.prompt.clone());
                dto.prompt_runs = Some(projector.project(&c.prompt));
                dto.givens = c.givens.clone();
                dto.given_runs = c
                    .givens
                    .iter()
                    .map(|given| projector.project(given))
                    .collect();
                dto.locator = c.locator.as_ref().map(ToString::to_string);
                dto.points = c.points.clone();
                dto.point_runs = c
                    .points
                    .iter()
                    .map(|point| projector.project(point))
                    .collect();
                dto.note = c.note.clone();
                dto.note_runs = c.note.as_deref().map(|note| projector.project(note));
                match trace.excerpt(c) {
                    Ok(ex) => dto.excerpt = Some(excerpt_dto(&ex.capped_for_display())),
                    Err(e) => dto.excerpt_error = Some(format!("{e:#}")),
                }
            }
            dto.prediction = session
                .prediction(session.current_index())
                .map(str::to_string)
                .filter(|p| !p.is_empty());
        }
        Phase::Done => {
            let s = session.summary();
            dto.summary = Some(SummaryDto {
                passed: s.passed,
                partly: s.partly,
                failed: s.failed,
                weak: s.weak.iter().map(|i| i + 1).collect(),
                total: session.total(),
            });
        }
    }
    dto
}

pub(super) fn browse_payload(browsing: Option<&Browsing>) -> BrowseDto {
    match browsing {
        Some(b) => {
            let mut projector = DisplayProjector::default();
            BrowseDto {
                phase: "browse",
                label: b.label.clone(),
                cards: b
                    .cards
                    .iter()
                    .map(|card| {
                        card_dto(
                            &b.keys.for_card(card),
                            CardView::project(card, &mut projector),
                            card.id(),
                        )
                    })
                    .collect(),
            }
        }
        None => BrowseDto {
            phase: "select",
            label: "select decks".to_string(),
            cards: Vec::new(),
        },
    }
}

/// A choice card's options are seeded by the card id plus its appearance
/// count, so they're stable across `/api/state` and `/api/choose` yet
/// reshuffle next time the card is served.
pub(super) fn review_state(
    reviewing: Option<&Reviewing>,
    store: &Store,
    save_error: Option<&str>,
    study_revision: u64,
) -> StateDto {
    let Some(r) = reviewing else {
        return StateDto {
            kind: "review",
            study_revision,
            phase: "select",
            card: None,
            choices: None,
            choices_multiple: None,
            choice_runs: None,
            keypoints: None,
            keypoint_runs: None,
            introducing: false,
            topic_first: false,
            mode: mode_name(Mode::default()),
            depth: depth_name(Depth::default()),
            input: input_name(Input::default()),
            remaining: 0,
            initial: 0,
            reviews: 0,
            passed: 0,
            failed: 0,
            introduced: 0,
            partial: 0,
            can_restart: false,
            next_due_ms: None,
            due_left: 0,
            new_left: 0,
            met_total: 0,
            deck_total: 0,
            recognize_gap: None,
            label: "select decks".to_string(),
            topology: None,
            region: None,
            save_error: save_error.map(str::to_string),
            load_warnings: Vec::new(),
            track_confidence: false,
        };
    };
    let session = &r.session;
    // Every fact here comes from the shared `crate::review` contract, the same
    // state embedded mobile renders; this envelope only adds wire naming and
    // serve-held context.
    let s = review::state(session, store, &r.augment, &r.source_bases, None);
    let card_with_citation = s.card.zip(session.current()).map(|(view, c)| {
        let mut dto = card_dto(&r.keys.for_card(c), view, c.id());
        // A cache can hold several like-named topologies (decks sharing a
        // store); the card id disambiguates which one actually applies.
        if let Some(name) = &r.topology_name
            && let Some((topo, regions, current)) = r
                .augment
                .topologies()
                .iter()
                .filter(|t| t.name == *name)
                .find_map(|t| {
                    c.id()
                        .as_deref()
                        .and_then(|id| t.region_path(id))
                        .map(|(rg, cur)| (t, rg, cur))
                })
        {
            let locks = session.locks(store);
            let locked = locks.locked_ids_everywhere();
            dto.crumb = Some(CrumbDto {
                regions: regions.into_iter().map(str::to_string).collect(),
                current,
                cells: topo
                    .regions
                    .iter()
                    .map(|reg| {
                        crate::session::card_cells(
                            &reg.cards,
                            locked,
                            store,
                            now_ms(),
                            session.retire_after_days(),
                        )
                    })
                    .collect(),
            });
        }
        dto
    });
    StateDto {
        kind: "review",
        study_revision,
        phase: if s.finished { "done" } else { "review" },
        card: card_with_citation,
        choices: s.choices,
        choices_multiple: s.choices_multiple,
        choice_runs: s.choice_runs,
        keypoints: s.keypoints,
        keypoint_runs: s.keypoint_runs,
        introducing: s.introducing,
        topic_first: s.topic_first,
        mode: mode_name(s.mode),
        depth: depth_name(s.depth),
        input: input_name(s.input),
        remaining: s.remaining,
        initial: s.initial,
        reviews: s.reviews,
        passed: s.passed,
        failed: s.failed,
        introduced: s.introduced,
        partial: s.partial,
        can_restart: s.can_restart,
        next_due_ms: s.next_due_ms,
        due_left: s.due_left,
        new_left: s.new_left,
        met_total: s.met_total,
        deck_total: s.deck_total,
        recognize_gap: s.recognize_gap,
        label: r.label.clone(),
        topology: r.topology_name.clone(),
        region: r.region_name.clone(),
        save_error: save_error.map(str::to_string),
        load_warnings: r.load_warnings.clone(),
        track_confidence: session.tracks_confidence(),
    }
}

fn citation_dto(view: review::CitationView) -> CitationDto {
    CitationDto {
        locator: view.locator,
        excerpt: view.excerpt.map(|excerpt| ExcerptDto {
            path: excerpt.path,
            lines: excerpt
                .lines
                .into_iter()
                .map(|line| LineDto {
                    n: line.n,
                    text: line.text,
                })
                .collect(),
            truncated: excerpt.truncated,
            prose: excerpt.prose,
        }),
        error: view.error,
    }
}

pub(super) fn walk_phase_name(phase: walk::Phase) -> &'static str {
    match phase {
        walk::Phase::Front => "front",
        walk::Phase::Answer => "answer",
        walk::Phase::Done => "done",
    }
}

pub(super) fn walk_dto(w: &Walking, study_revision: u64, save_error: Option<&str>) -> WalkDto {
    let session = &w.session;
    let card = session.current();
    let question = session.question();
    let mut projector = DisplayProjector::default();
    let card_dto = card.map(|c| {
        let mut dto = card_dto(
            &w.keys.for_card(c),
            CardView::project(c, &mut projector),
            c.id(),
        );
        dto.citations = review::resolve_citations(c, Some(&w.info.source_base))
            .into_iter()
            .map(citation_dto)
            .collect();
        dto
    });
    let choice_runs = question.as_ref().map(|q| {
        q.options
            .iter()
            .map(|option| projector.project(option))
            .collect()
    });
    WalkDto {
        kind: "walk",
        phase: walk_phase_name(session.phase()),
        card: card_dto,
        choices_multiple: question
            .as_ref()
            .is_some_and(|q| q.multiple)
            .then_some(true),
        choices: question.map(|q| q.options),
        choice_runs,
        topic_first: session.topic_first(),
        mode: mode_name(session.mode()),
        input: input_name(card.and_then(|c| c.input).unwrap_or_default()),
        position: session.position(),
        total: session.total(),
        label: w.label.clone(),
        study_revision,
        pick: session
            .pick()
            .map(|right| if right { "correct" } else { "wrong" }),
        save_error: save_error.map(str::to_string),
        tutorial: !session.allows_personal_writes(),
    }
}

pub(super) fn state_name(s: DeckState) -> &'static str {
    match s {
        DeckState::NotStarted => "new",
        DeckState::Started => "started",
        DeckState::Finished => "finished",
        DeckState::ExamDue => "examdue",
    }
}

pub(super) fn deck_drawer_dto(
    augment: &AugmentCache,
    store: &Store,
    deck: &Deck,
    retire_after_days: Option<u32>,
) -> DeckDrawerDto {
    let deck_tokens: HashSet<String> = deck.deck_token.iter().cloned().collect();
    let now = now_ms();
    // A flat per-card heatmap over the whole deck, in file order; a topology (if
    // any) re-groups the same signal into named regions below. The learned
    // bands are pinned to Recall retrievability: a deck-wide signal, not
    // per-session.
    let locked = crate::session::LockGraph::build(&deck.cards)
        .evaluate(store)
        .locked_ids(&deck.cards);
    let heatmap = crate::session::deck_cells(&deck.cards, &locked, store, now, retire_after_days);
    let topologies = augment
        .topologies_for(&deck_tokens)
        .into_iter()
        .map(|t| TopologyInfoDto {
            name: t.name.clone(),
            principle: t.principle.clone(),
            regions: t
                .regions
                .iter()
                .map(|r| RegionInfoDto {
                    name: r.name.clone(),
                    cells: crate::session::card_cells(
                        &r.cards,
                        &locked,
                        store,
                        now,
                        retire_after_days,
                    ),
                })
                .collect(),
        })
        .collect();
    let seen = deck
        .cards
        .iter()
        .filter(|c| c.id().and_then(|id| store.get(&id)).is_some())
        .count();
    let graduated = deck
        .cards
        .iter()
        .filter(|c| crate::session::has_graduated(c, store))
        .count();
    let retired = deck
        .cards
        .iter()
        .filter(|c| crate::session::is_retired(c, store, retire_after_days))
        .count();
    DeckDrawerDto {
        description: deck.description.clone(),
        heatmap,
        topologies,
        total: deck.cards.len(),
        seen,
        graduated,
        retired,
    }
}

/// A Diagram unit's lib-side `src` is an absolute file path (the mobile
/// projection reads it directly); over HTTP it becomes the same opaque
/// `/img/<key>` URL every card image uses.
fn web_units(
    keys: &PictureAddresses,
    units: Vec<crate::render::ContentUnit>,
) -> Vec<crate::render::ContentUnit> {
    units
        .into_iter()
        .map(|unit| match unit {
            crate::render::ContentUnit::Diagram {
                src,
                width,
                height,
                alt,
                regions,
                revealed_alt,
            } => crate::render::ContentUnit::Diagram {
                src: keys.address(&src),
                width,
                height,
                alt,
                regions,
                revealed_alt,
            },
            other => other,
        })
        .collect()
}

pub(super) fn card_dto(keys: &PictureAddresses, view: CardView, id: Option<String>) -> CardDto {
    let img_dto = |i: &review::ImageView| ImageDto {
        src: keys.address(&i.src),
        alt: i.alt.clone(),
        regions: i.regions.clone(),
        crop: i.crop.clone(),
    };
    CardDto {
        id,
        images: view.images.iter().map(&img_dto).collect(),
        images_back: view.images_back.iter().map(&img_dto).collect(),
        front: view.front,
        front_runs: view.front_runs,
        front_units: view.front_units.map(|units| web_units(keys, units)),
        front_steps: view
            .front_steps
            .into_iter()
            .map(|step| FrontStepDto {
                front: step.front,
                front_runs: step.front_runs,
                front_units: step.front_units.map(|units| web_units(keys, units)),
                rects_revealed: step.rects_revealed,
            })
            .collect(),
        hole_steps: view.hole_steps,
        topic_context: view.topic_context,
        topic_context_runs: view.topic_context_runs,
        topic_context_units: web_units(keys, view.topic_context_units),
        back: view.back,
        back_runs: view.back_runs,
        back_units: web_units(keys, view.back_units),
        answer_steps: view
            .answer_steps
            .into_iter()
            .map(|step| match step {
                crate::render::AnswerStep::Quote {
                    back_from,
                    back_to,
                    units,
                } => crate::render::AnswerStep::Quote {
                    back_from,
                    back_to,
                    units: web_units(keys, units),
                },
                line => line,
            })
            .collect(),
        reshaped: view.reshaped,
        note: view
            .note
            .into_iter()
            .map(|note| NoteDto {
                badge: note.badge,
                units: web_units(keys, note.units),
            })
            .collect(),
        hints: view
            .hints
            .into_iter()
            .map(|units| web_units(keys, units))
            .collect(),
        citations: view.citations.into_iter().map(citation_dto).collect(),
        crumb: None,
    }
}

pub(super) fn input_name(input: Input) -> &'static str {
    match input {
        Input::Type => "type",
        Input::Draw => "draw",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_lists_preserve_every_pattern_in_order() {
        let patterns = [
            KeyPattern {
                key: Key::Char('x'),
                ctrl: false,
            },
            KeyPattern {
                key: Key::Enter,
                ctrl: true,
            },
        ];

        let keys = key_list(&patterns);

        assert_eq!(2, keys.len(), "every configured pattern is served");
        assert_eq!(("x", false), (keys[0].k.as_str(), keys[0].ctrl));
        assert_eq!(("Enter", true), (keys[1].k.as_str(), keys[1].ctrl));
    }

    #[test]
    fn every_exam_strictness_has_its_wire_name() {
        for (strictness, expected) in [
            (Strictness::Strict, "strict"),
            (Strictness::Balanced, "balanced"),
            (Strictness::Lenient, "lenient"),
        ] {
            assert_eq!(
                expected,
                strictness_name(strictness),
                "wire name for {strictness:?}"
            );
        }
    }

    #[test]
    fn resolved_citations_preserve_each_authored_locator_without_roots() {
        let mut card = crate::card::Card::plain(
            std::sync::Arc::from("subject"),
            "question".to_string(),
            vec!["answer".to_string()],
            Vec::new(),
            1,
        );
        card.citations.push(crate::card::SourceCitation {
            locator: crate::locator::Locator {
                key: "src".to_string(),
                target: crate::locator::Target::File {
                    path: "one.rs".to_string(),
                    range: Some((2, 3)),
                },
            },
            fingerprint: None,
            asset: None,
            line: 2,
        });
        card.citations.push(crate::card::SourceCitation {
            locator: crate::locator::Locator {
                key: "frozen".to_string(),
                target: crate::locator::Target::Passage,
            },
            fingerprint: None,
            asset: None,
            line: 3,
        });

        let citations = review::resolve_citations(&card, None);

        assert_eq!(2, citations.len(), "every authored citation is served");
        assert_eq!("src:one.rs:2-3", citations[0].locator);
        assert_eq!("frozen", citations[1].locator);
        assert!(
            citations
                .iter()
                .all(|citation| { citation.excerpt.is_none() && citation.error.is_none() })
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_passed_exam_names_every_newly_unlocked_deck() {
        let _lock = crate::testutil::exec_lock();
        let (dir, decks) = crate::sources::testkit::workspace_decks();
        let base = decks.join("base.md");
        std::fs::write(
            &base,
            "---\nformat-version: 1\nid: deck-base\n---\n## base\nanswer\n<!-- id: card-base -->\n",
        )
        .unwrap();
        let base = crate::sources::testkit::sourced(base);
        std::fs::write(
            decks.join("advanced.md"),
            "---\nrequires: base\n---\n## advanced\nanswer\n",
        )
        .unwrap();
        let cli = crate::testutil::fake_cli(
            dir.path(),
            "input=$(cat)\ncase \"$input\" in\n*'\"grades\"'*) printf '%s' '{\"grades\":[{\"verdict\":\"pass\",\"feedback\":\"ok\",\"missed\":[]}]}' ;;\n*'\"questions\"'*) printf '%s' '{\"questions\":[{\"shape\":\"fix\",\"idea\":1,\"prompt\":\"why\",\"points\":[\"ground truth\"]}]}' ;;\n*) printf '%s' '{\"ideas\":[\"m\"]}' ;;\nesac",
        );
        let deck = crate::deck::Deck::load(&base).unwrap();
        let mut store = crate::store::Store::open(dir.path().join("p.json")).unwrap();
        let mut sitting = exam::Sitting::start(
            &deck,
            exam::sitting_start(&deck, &store, 0, None),
            Strictness::Balanced,
            crate::config::ExamConfig::default(),
            crate::testutil::ask_config(&cli),
        );
        for _ in 0..500 {
            let _ = sitting.poll(&mut store, 0, None);
            if !sitting.thinking() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        sitting.set_answer("answer".to_string());
        sitting.submit();
        for _ in 0..500 {
            let _ = sitting.poll(&mut store, 0, None);
            if !sitting.thinking() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            sitting.result().is_some_and(|result| result.count().passed),
            "the fixture must reach a passing result: phase={:?}, error={:?}",
            sitting.phase(),
            sitting.error()
        );

        let dto = exam_dto(
            &Examining {
                sitting,
                deck_path: base,
                prepared: None,
            },
            &store,
        );

        assert_eq!(
            vec!["advanced.md"],
            dto.unlocks,
            "a pass exposes exactly the direct dependents"
        );
        assert!(
            dto.exam_high_mark
                .as_deref()
                .is_some_and(|line| line.starts_with("mastered (")),
            "a perfect full sitting reports the deck mastered: {:?}",
            dto.exam_high_mark
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_exam_dto_reports_unsourced_topics_and_whether_the_exam_changed() {
        let _lock = crate::testutil::exec_lock();
        let (dir, decks) = crate::sources::testkit::workspace_decks();
        let base = decks.join("base.md");
        std::fs::write(
            &base,
            "---\nformat-version: 1\nid: deck-base\n---\n\
             # Core\n<!-- id: topic-core -->\n\n## base\nanswer\n<!-- id: card-base -->\n\n\
             # Terms\n<!-- id: topic-terms -->\n\n## term\nanswer\n<!-- id: card-term -->\n",
        )
        .unwrap();
        crate::stamp::stamp_deck(&base).unwrap();
        let live = dir.path().join("live");
        std::fs::create_dir_all(&live).unwrap();
        let file = live.join("base.txt");
        std::fs::write(&file, "the source of base\n").unwrap();
        crate::sources::commands::add(
            crate::sources::commands::AddRequest {
                deck: &base,
                files: vec![file],
                root: Some(("live".to_string(), live)),
                key: None,
                topics: vec!["topic-core".to_string()],
            },
            &crate::config::ExamConfig::default(),
        )
        .unwrap();
        let cli = crate::testutil::fake_cli(
            dir.path(),
            "input=$(cat)\ncase \"$input\" in\n*'\"grades\"'*) printf '%s' '{\"grades\":[{\"verdict\":\"pass\",\"feedback\":\"ok\",\"missed\":[]}]}' ;;\n*'\"questions\"'*) printf '%s' '{\"questions\":[{\"shape\":\"fix\",\"idea\":1,\"prompt\":\"why\",\"points\":[\"ground truth\"]}]}' ;;\n*) printf '%s' '{\"ideas\":[\"m\"]}' ;;\nesac",
        );
        let deck = crate::deck::Deck::load(&base).unwrap();
        let mut store = crate::store::Store::open(dir.path().join("p.json")).unwrap();
        let sitting = exam::Sitting::start(
            &deck,
            exam::sitting_start(&deck, &store, 0, None),
            Strictness::Balanced,
            crate::config::ExamConfig::default(),
            crate::testutil::ask_config(&cli),
        );
        let mut examining = Examining {
            sitting,
            deck_path: base.clone(),
            prepared: None,
        };
        for _ in 0..500 {
            let _ = examining.sitting.poll(&mut store, 0, None);
            if !examining.sitting.thinking() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let stale = crate::store::ExamStamp {
            sourced: "other".to_string(),
            unsourced_cards: Vec::new(),
        };
        store.set_deck_passed("deck-base", 5, &stale);
        assert!(
            !exam_dto(&examining, &store).exam_changed,
            "before results a stale standing is not reported changed"
        );
        examining.sitting.set_answer("answer".to_string());
        examining.sitting.submit();
        for _ in 0..500 {
            let _ = examining.sitting.poll(&mut store, 0, None);
            if !examining.sitting.thinking() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            examining.sitting.result().is_some(),
            "setup: the sitting reached results: {:?}",
            examining.sitting.error()
        );

        let dto = exam_dto(&examining, &store);
        assert_eq!(
            vec!["Terms".to_string()],
            dto.unsourced_topics,
            "the topic no source grounds is listed by its heading"
        );
        assert!(
            dto.exam_changed,
            "a standing earned on a different stamp is changed once results are in"
        );
    }

    #[cfg(unix)]
    #[test]
    fn exam_result_parts_omits_topics_that_drew_no_question_and_renumbers_grades() {
        let _lock = crate::testutil::exec_lock();
        let (dir, decks) = crate::sources::testkit::workspace_decks();
        let path = decks.join("three.md");
        std::fs::write(
            &path,
            "---\nformat-version: 1\nid: deck-three\n---\n\
             # A\n<!-- id: topic-a -->\n\n## a1\nx\n<!-- id: card-a1 -->\n\n\
             # B\n<!-- id: topic-b -->\n\n## b1\nx\n<!-- id: card-b1 -->\n\n\
             # C\n<!-- id: topic-c -->\n\n## c1\nx\n<!-- id: card-c1 -->\n",
        )
        .unwrap();
        let path = crate::sources::testkit::sourced(path);
        let cli = crate::testutil::fake_cli(
            dir.path(),
            "cat >/dev/null; printf '%s' '{\"grades\":[{\"verdict\":\"pass\",\"feedback\":\"ok\",\"missed\":[]},{\"verdict\":\"fail\",\"feedback\":\"no\",\"missed\":[\"p\"]}]}'",
        );
        let deck = crate::deck::Deck::load(&path).unwrap();
        let mut store = crate::store::Store::open(dir.path().join("p.json")).unwrap();
        let question = |topic: usize| exam::ExamQuestion {
            prompt: format!("q{topic}"),
            points: vec!["p".to_string()],
            topic,
            ..Default::default()
        };
        let graded = |asked: [usize; 2], store: &mut crate::store::Store| {
            let mut sitting = exam::Sitting::from_prepared(
                &deck,
                crate::exam_status::examined_topics(&deck),
                asked.into_iter().map(question).collect(),
                vec![String::new(); 2],
                crate::exam_ideas::IdeasDocument::parse(r#"{"version":1,"topics":{}}"#).unwrap(),
                exam::sitting_start(&deck, store, 0, None),
                Strictness::Balanced,
                crate::config::ExamConfig::default(),
                crate::testutil::ask_config(&cli),
            );
            for _ in 0..2 {
                sitting.set_answer("answer".to_string());
                sitting.submit();
            }
            for _ in 0..500 {
                let _ = sitting.poll(store, 0, None);
                if !sitting.thinking() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert!(
                sitting.result().is_some(),
                "the fixture must reach a result: phase={:?}, error={:?}",
                sitting.phase(),
                sitting.error()
            );
            sitting
        };

        let middle = graded([0, 2], &mut store);
        let parts = exam_result_parts(&middle);
        assert_eq!(
            vec!["topic-a", "topic-c"],
            parts
                .topics
                .iter()
                .map(|t| t.topic_id.as_str())
                .collect::<Vec<_>>(),
            "the middle topic drew no question and is not listed"
        );
        assert_eq!(
            vec![true, false],
            parts.topics.iter().map(|t| t.pass).collect::<Vec<_>>(),
            "each listed topic keeps its own verdict"
        );
        assert_eq!(
            vec![0, 1],
            exam_grades(&middle, &parts)
                .iter()
                .map(|g| g.topic)
                .collect::<Vec<_>>(),
            "grades index the listed topics"
        );

        let trailing = graded([0, 1], &mut store);
        let parts = exam_result_parts(&trailing);
        assert_eq!(
            vec!["topic-a", "topic-b"],
            parts
                .topics
                .iter()
                .map(|t| t.topic_id.as_str())
                .collect::<Vec<_>>(),
            "a trailing topic with no score entry is not listed either"
        );
        assert_eq!(
            vec![0, 1],
            exam_grades(&trailing, &parts)
                .iter()
                .map(|g| g.topic)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn deck_drawer_total_counts_unstamped_cards_the_heatmap_omits() {
        let dir = tempfile::tempdir().unwrap();
        let deck_path = dir.path().join("rust.md");
        std::fs::write(
            &deck_path,
            "---\nformat-version: 1\nid: \"deck-rust\"\n---\n## q1\na1\n<!-- id: card-q1 -->\n## q2\na2\n",
        )
        .unwrap();
        let deck = Deck::load(&deck_path).unwrap();
        let store = Store::open(dir.path().join("deck1.json")).unwrap();
        let augment = AugmentCache::open(dir.path().join("deck1-generated.json"));

        let dto = deck_drawer_dto(&augment, &store, &deck, None);

        assert_eq!(2, dto.total, "both cards count toward the deck size");
        assert_eq!(
            1,
            dto.heatmap.len(),
            "only the stamped card lands in the heatmap"
        );
        assert_eq!(
            (0, 0, 0),
            (dto.seen, dto.graduated, dto.retired),
            "a fresh deck's funnel is all zeros (each hidden client-side)"
        );
    }

    #[test]
    fn deck_drawer_funnel_counts_nest_total_seen_graduated_retired() {
        use crate::scheduler::{Fsrs, Grade, Scheduler};

        let dir = tempfile::tempdir().unwrap();
        let deck_path = dir.path().join("rust.md");
        std::fs::write(
            &deck_path,
            "---\nformat-version: 1\nid: \"deck-rust\"\n---\n\
             ## a\n1\n<!-- id: card-a -->\n\
             ## b\n2\n<!-- id: card-b -->\n\
             ## c\n3\n<!-- id: card-c -->\n\
             ## d\n4\n<!-- id: card-d -->\n",
        )
        .unwrap();
        let deck = Deck::load(&deck_path).unwrap();
        let augment = AugmentCache::open(dir.path().join("deck1-generated.json"));
        let mut store = Store::open(dir.path().join("deck1.json")).unwrap();
        let now = 1_000_000;
        let sched = Fsrs::default();

        // a: untouched (no store entry) → unseen.
        // b: a bare store entry → seen only.
        store.get_or_insert(&deck.cards[1].id().unwrap());
        // c: two real Recall Goods → graduated (state 2) at a sub-cap interval.
        let c = store.get_or_insert(&deck.cards[2].id().unwrap());
        sched.apply(c, Depth::Recall, Grade::Pass, now, false);
        sched.apply(c, Depth::Recall, Grade::Pass, now, false);
        assert!(
            c.schedule(Depth::Recall).is_some_and(|f| f.graduated()),
            "two Goods must graduate the card"
        );
        // d: a matured Review state past the retire cap → retired (and graduated).
        store.get_or_insert(&deck.cards[3].id().unwrap()).recall = Some(crate::store::FsrsState {
            state: 2,
            stability: 400.0,
            scheduled_days: 400,
            due_ms: now + 400 * 86_400_000,
            ..Default::default()
        });

        let dto = deck_drawer_dto(&augment, &store, &deck, Some(365));

        assert_eq!(4, dto.total);
        assert_eq!(3, dto.seen, "b, c, d have store entries");
        assert_eq!(2, dto.graduated, "c and d reached FSRS review");
        assert_eq!(1, dto.retired, "only d is past the 365-day cap");
        assert!(
            dto.total >= dto.seen && dto.seen >= dto.graduated && dto.graduated >= dto.retired,
            "the funnel must nest: {} >= {} >= {} >= {}",
            dto.total,
            dto.seen,
            dto.graduated,
            dto.retired
        );
    }
}
