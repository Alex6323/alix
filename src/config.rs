use std::{
    fmt,
    path::{Component, Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Tab,
    Esc,
    Backspace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyPattern {
    pub key: Key,
    pub ctrl: bool,
}

impl KeyPattern {
    pub fn is_plain_char(&self) -> bool {
        matches!(self.key, Key::Char(_)) && !self.ctrl
    }
}

impl fmt::Display for KeyPattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.ctrl {
            write!(f, "Ctrl-")?;
        }
        match self.key {
            Key::Char(' ') => write!(f, "SPACE"),
            // After "Ctrl-" the letter reads better uppercased (Ctrl-S).
            Key::Char(c) if self.ctrl => write!(f, "{}", c.to_uppercase()),
            Key::Char(c) => write!(f, "{c}"),
            Key::Enter => write!(f, "ENTER"),
            Key::Tab => write!(f, "TAB"),
            Key::Esc => write!(f, "ESC"),
            Key::Backspace => write!(f, "BACKSPACE"),
        }
    }
}

pub fn parse_key(s: &str) -> Result<KeyPattern> {
    let lower = s.trim().to_lowercase();
    let (ctrl, name) = match lower.strip_prefix("ctrl-") {
        Some(rest) => (true, rest),
        None => (false, lower.as_str()),
    };
    let key = match name {
        "space" => Key::Char(' '),
        "enter" | "return" => Key::Enter,
        "tab" => Key::Tab,
        "esc" | "escape" => Key::Esc,
        "backspace" => Key::Backspace,
        _ => {
            let mut chars = name.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => Key::Char(c),
                _ => bail!(
                    "invalid key {s:?}: expected a single character, \
                     space/enter/tab/esc/backspace, or a ctrl- prefix"
                ),
            }
        }
    };
    Ok(KeyPattern { key, ctrl })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bindings {
    pub failed: Vec<KeyPattern>,
    pub partly: Vec<KeyPattern>,
    pub passed: Vec<KeyPattern>,
    pub up: Vec<KeyPattern>,
    pub down: Vec<KeyPattern>,
    pub reveal: Vec<KeyPattern>,
    pub submit: Vec<KeyPattern>,
    pub skip: Vec<KeyPattern>,
    pub remove: Vec<KeyPattern>,
    pub cont: Vec<KeyPattern>,
    pub restart: Vec<KeyPattern>,
    pub ask: Vec<KeyPattern>,
    pub context: Vec<KeyPattern>,
    pub hint: Vec<KeyPattern>,
    pub make_note: Vec<KeyPattern>,
    pub make_card: Vec<KeyPattern>,
    pub quit: Vec<KeyPattern>,
}

impl Default for Bindings {
    fn default() -> Self {
        let keys = |list: &[&str]| list.iter().map(|s| parse_key(s).unwrap()).collect();
        Self {
            failed: keys(&["1", "f"]),
            partly: keys(&["2", "p"]),
            passed: keys(&["3", "n"]),
            up: keys(&["k"]),
            down: keys(&["j"]),
            reveal: keys(&["space", "enter"]),
            submit: keys(&["enter"]),
            skip: keys(&[]),
            remove: keys(&[]),
            cont: keys(&["space", "enter"]),
            restart: keys(&["r"]),
            ask: keys(&["a"]),
            context: keys(&["c"]),
            hint: keys(&["i"]),
            make_note: keys(&["ctrl-s"]),
            make_card: keys(&["ctrl-d"]),
            quit: keys(&["esc"]),
        }
    }
}

impl Bindings {
    pub fn label(list: &[KeyPattern]) -> String {
        list.first().map(|p| p.to_string()).unwrap_or_default()
    }

    fn actions(&self) -> [(&'static str, &[KeyPattern]); 17] {
        [
            ("failed", &self.failed),
            ("partly", &self.partly),
            ("passed", &self.passed),
            ("up", &self.up),
            ("down", &self.down),
            ("reveal", &self.reveal),
            ("submit", &self.submit),
            ("skip", &self.skip),
            ("remove", &self.remove),
            ("continue", &self.cont),
            ("restart", &self.restart),
            ("ask", &self.ask),
            ("context", &self.context),
            ("hint", &self.hint),
            ("make_note", &self.make_note),
            ("make_card", &self.make_card),
            ("quit", &self.quit),
        ]
    }
}

type Phases = &'static [(&'static str, &'static [&'static str])];

const REVIEW_PHASES: Phases = &[
    (
        "question",
        &["quit", "context", "hint", "remove", "skip", "reveal"],
    ),
    (
        "line introduction",
        &["quit", "context", "remove", "ask", "reveal"],
    ),
    (
        "choice question",
        &[
            "quit", "context", "hint", "remove", "skip", "submit", "up", "down",
        ],
    ),
    (
        "typed question",
        &["quit", "context", "hint", "remove", "skip", "submit"],
    ),
    (
        "graded answer",
        &[
            "quit", "context", "remove", "ask", "failed", "partly", "passed",
        ],
    ),
    (
        "continued answer",
        &["quit", "context", "remove", "ask", "failed", "continue"],
    ),
    (
        "key-point checklist",
        &["quit", "context", "remove", "ask", "up", "down"],
    ),
    ("summary", &["quit", "restart"]),
    ("tutor", &["make_note", "make_card"]),
    ("trace question", &["quit", "reveal"]),
    (
        "trace answer",
        &["quit", "ask", "failed", "partly", "passed"],
    ),
];

const BROWSE_PHASES: Phases = &[("browse", &["next", "prev", "quit"])];

fn check_collisions(set: &str, phases: Phases, actions: &[(&str, &[KeyPattern])]) -> Result<()> {
    for (phase, live) in phases {
        let bound: Vec<_> = actions
            .iter()
            .filter(|(name, _)| live.contains(name))
            .collect();
        for (i, (first, first_keys)) in bound.iter().enumerate() {
            for (second, second_keys) in &bound[i + 1..] {
                if let Some(key) = first_keys.iter().find(|key| second_keys.contains(key)) {
                    bail!(
                        "key {key} is bound to both {set}.{first} and {set}.{second}, \
                         which are live together in the {phase} phase"
                    );
                }
            }
        }
    }
    Ok(())
}

fn check_submit(submit: &[KeyPattern]) -> Result<()> {
    if let Some(key) = submit.iter().find(|key| key.is_plain_char()) {
        bail!("review.submit cannot use the plain key {key}: answer fields would type it as text");
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickerKeys {
    pub up: Vec<KeyPattern>,
    pub down: Vec<KeyPattern>,
    pub open: Vec<KeyPattern>,
    pub back: Vec<KeyPattern>,
    pub filter: Vec<KeyPattern>,
    pub depth: Vec<KeyPattern>,
    pub recognize: Vec<KeyPattern>,
    pub recall: Vec<KeyPattern>,
    pub reconstruct: Vec<KeyPattern>,
    pub cram: Vec<KeyPattern>,
    pub confidence: Vec<KeyPattern>,
    pub skip_introduction: Vec<KeyPattern>,
}

impl Default for PickerKeys {
    fn default() -> Self {
        let keys = |list: &[&str]| list.iter().map(|s| parse_key(s).unwrap()).collect();
        Self {
            up: keys(&["k"]),
            down: keys(&["j"]),
            open: keys(&["l"]),
            back: keys(&["h"]),
            filter: keys(&["/", "ctrl-f"]),
            depth: keys(&["v"]),
            recognize: keys(&["1"]),
            recall: keys(&["2"]),
            reconstruct: keys(&["3"]),
            cram: keys(&["c"]),
            confidence: keys(&["f"]),
            skip_introduction: keys(&["s"]),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowseBindings {
    pub next: Vec<KeyPattern>,
    pub prev: Vec<KeyPattern>,
    pub quit: Vec<KeyPattern>,
}

impl Default for BrowseBindings {
    fn default() -> Self {
        let keys = |list: &[&str]| list.iter().map(|s| parse_key(s).unwrap()).collect();
        Self {
            next: keys(&["l", "n", "space"]),
            prev: keys(&["h", "p"]),
            quit: keys(&["q", "esc"]),
        }
    }
}

impl BrowseBindings {
    fn actions(&self) -> [(&'static str, &[KeyPattern]); 3] {
        [
            ("next", &self.next),
            ("prev", &self.prev),
            ("quit", &self.quit),
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BackendKind {
    #[default]
    Claude,
    Gemini,
    Codex,
    Copilot,
}

impl BackendKind {
    pub const ALL: [BackendKind; 4] = [
        BackendKind::Claude,
        BackendKind::Gemini,
        BackendKind::Codex,
        BackendKind::Copilot,
    ];

    pub fn name(self) -> &'static str {
        match self {
            BackendKind::Claude => "claude",
            BackendKind::Gemini => "gemini",
            BackendKind::Codex => "codex",
            BackendKind::Copilot => "copilot",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskConfig {
    pub backend: BackendKind,
    pub command: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub timeout_secs: u64,
    pub progress: bool,
    pub idle_timeout_secs: Option<u64>,
    pub permission_mode: String,
    pub allowed_tools: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub source_access: bool,
    pub preflight_threshold: u64,
}

impl Default for AskConfig {
    fn default() -> Self {
        Self {
            backend: BackendKind::Claude,
            command: "claude".to_string(),
            model: None,
            effort: None,
            timeout_secs: 120,
            progress: false,
            idle_timeout_secs: None,
            permission_mode: "dontAsk".to_string(),
            allowed_tools: vec!["WebFetch".to_string(), "WebSearch".to_string()],
            cwd: None,
            source_access: false,
            preflight_threshold: 5_000_000,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenerateDeckConfig {
    pub model: Option<String>,
    pub timeout_secs: u64,
    pub idle_timeout_secs: u64,
    pub max_cards: usize,
    pub language: Option<String>,
    pub audience: Option<String>,
    pub card_style: GenerateCardStyle,
    pub extra: Option<String>,
    pub prompt: Option<String>,
    pub review: bool,
}

impl Default for GenerateDeckConfig {
    fn default() -> Self {
        Self {
            model: None,
            timeout_secs: 3600,
            idle_timeout_secs: 300,
            max_cards: 100,
            language: None,
            audience: None,
            card_style: GenerateCardStyle::default(),
            extra: None,
            prompt: None,
            review: false,
        }
    }
}

impl GenerateDeckConfig {
    pub fn idle_timeout(&self) -> Option<u64> {
        (self.idle_timeout_secs > 0).then_some(self.idle_timeout_secs)
    }

    pub fn timeout_for(&self, structured_progress: bool) -> u64 {
        if structured_progress {
            self.timeout_secs
        } else {
            self.idle_timeout().map_or(self.timeout_secs, |fallback| {
                self.timeout_secs.min(fallback)
            })
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[cfg_attr(feature = "full", derive(clap::ValueEnum))]
pub enum GenerateCardStyle {
    #[default]
    Mixed,
    Plain,
    Cloze,
    AuthoredChoices,
}

impl GenerateCardStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mixed => "mixed",
            Self::Plain => "plain",
            Self::Cloze => "cloze",
            Self::AuthoredChoices => "authored-choices",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "mixed" => Some(Self::Mixed),
            "plain" => Some(Self::Plain),
            "cloze" => Some(Self::Cloze),
            "authored-choices" => Some(Self::AuthoredChoices),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "full", derive(clap::ValueEnum))]
pub enum Strictness {
    Strict,
    #[default]
    Balanced,
    Lenient,
}

impl Strictness {
    pub fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "strict" => Some(Self::Strict),
            "balanced" => Some(Self::Balanced),
            "lenient" => Some(Self::Lenient),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExamConfig {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub timeout_secs: u64,
    pub pass_threshold: f64,
    pub strictness: Strictness,
    pub extra: Option<String>,
}

impl Default for ExamConfig {
    fn default() -> Self {
        Self {
            model: None,
            effort: None,
            timeout_secs: 3600,
            pass_threshold: 1.0,
            strictness: Strictness::default(),
            extra: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceConfig {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub timeout_secs: u64,
    pub extra: Option<String>,
}

impl Default for TraceConfig {
    fn default() -> Self {
        Self {
            model: None,
            effort: Some("high".to_string()),
            timeout_secs: 600,
            extra: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiConfig {
    pub model: Option<String>,
    pub distractor_count: usize,
    pub variant_count: usize,
    pub keypoint_count: usize,
    pub timeout_secs: u64,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            model: None,
            distractor_count: 3,
            variant_count: 4,
            keypoint_count: 5,
            timeout_secs: 300,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Audience {
    #[default]
    Adult,
    Kids,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServeConfig {
    pub port: u16,
    pub audience: Audience,
}

impl Default for ServeConfig {
    fn default() -> Self {
        Self {
            port: 7777,
            audience: Audience::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogConfig {
    pub max_bytes: u64,
    pub verbose: bool,
}

impl Default for LogConfig {
    fn default() -> Self {
        Self {
            max_bytes: crate::log::DEFAULT_MAX_BYTES,
            verbose: false,
        }
    }
}

// Not `Eq`: `retention` is an `f64`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReviewConfig {
    pub retention: f64,
    pub recognize_retention: f64,
    pub retire_after_days: Option<u32>,
    pub introduction_cooldown_ms: u64,
    pub short_term: bool,
    pub max_session: Option<usize>,
    pub new_cards_percent: Option<u8>,
    pub deadline: Option<chrono::NaiveDate>,
    pub deadline_ramp_days: u32,
}

impl Default for ReviewConfig {
    fn default() -> Self {
        Self {
            retention: 0.9,
            recognize_retention: crate::scheduler::DEFAULT_RECOGNIZE_RETENTION,
            retire_after_days: Some(crate::session::DEFAULT_RETIRE_AFTER_DAYS),
            introduction_cooldown_ms: crate::scheduler::DEFAULT_INTRODUCTION_COOLDOWN_MS,
            short_term: true,
            max_session: None,
            new_cards_percent: None,
            deadline: None,
            deadline_ramp_days: 14,
        }
    }
}

pub const LOCAL_MANIFEST: &str = "alix.local.toml";

impl ReviewConfig {
    pub fn for_workspace(self, workspace_dir: &Path) -> Self {
        let local_manifest = crate::state::UserFiles::new(workspace_dir).local_manifest();
        let Ok(text) = std::fs::read_to_string(local_manifest) else {
            return self;
        };
        let Ok(raw) = toml::from_str::<RawLocalConfig>(&text) else {
            return self;
        };
        let mut review = self;
        if let Some(retention) = raw.review.retention {
            review.retention = retention.clamp(MIN_RETENTION, MAX_RETENTION);
        }
        if let Some(r) = raw.review.recognize_retention {
            review.recognize_retention = r.clamp(MIN_RETENTION, MAX_RETENTION);
        }
        if let Some(retire_after) = raw.review.retire_after
            && let Ok(days) = parse_retire_after(&retire_after)
        {
            review.retire_after_days = days;
        }
        if let Some(cooldown) = raw.review.introduction_cooldown
            && let Ok(ms) = parse_introduction_cooldown(&cooldown)
        {
            review.introduction_cooldown_ms = ms;
        }
        if let Some(short_term) = raw.review.short_term {
            review.short_term = short_term;
        }
        if let Some(n) = raw.review.max_session {
            review.max_session = Some(n);
        }
        if let Some(n) = raw.review.new_cards_percent {
            review.new_cards_percent = Some(n.min(100));
        }
        // Deadline/ramp apply only inside a real workspace: a bare folder has no
        // chip or lint to explain a ramping retention.
        if crate::workspace::is_workspace(workspace_dir) {
            if let Some(date) = raw.review.deadline
                && let Ok(d) = chrono::NaiveDate::parse_from_str(&date, "%Y-%m-%d")
            {
                review.deadline = Some(d);
            }
            if let Some(ramp) = raw.review.deadline_ramp
                && let Ok(days) = parse_ramp_days(&ramp)
            {
                review.deadline_ramp_days = days;
            }
        }
        review
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    pub keys: Bindings,
    pub picker: PickerKeys,
    pub browse: BrowseBindings,
    pub ask: AskConfig,
    pub generate: GenerateDeckConfig,
    pub exam: ExamConfig,
    pub trace: TraceConfig,
    pub ai: AiConfig,
    pub serve: ServeConfig,
    pub log: LogConfig,
    pub review: ReviewConfig,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawSharedConfig {
    #[serde(default)]
    keys: RawKeys,
    #[serde(default)]
    ask: RawAsk,
    #[serde(default)]
    generate: RawGenerate,
    #[serde(default)]
    exam: RawExam,
    #[serde(default)]
    trace: RawTrace,
    #[serde(default)]
    ai: RawAi,
    #[serde(default)]
    log: RawLog,
    #[serde(default)]
    review: RawReviewConfig,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawProfileConfig {
    #[serde(default)]
    keys: RawKeys,
    #[serde(default)]
    ask: RawAsk,
    #[serde(default)]
    generate: RawGenerate,
    #[serde(default)]
    exam: RawExam,
    #[serde(default)]
    trace: RawTrace,
    #[serde(default)]
    ai: RawAi,
    #[serde(default)]
    serve: RawServe,
    #[serde(default)]
    log: RawLog,
    #[serde(default)]
    review: RawReviewConfig,
    decks_root: Option<String>,
}

struct RawValues {
    keys: RawKeys,
    ask: RawAsk,
    generate: RawGenerate,
    exam: RawExam,
    trace: RawTrace,
    ai: RawAi,
    serve: RawServe,
    log: RawLog,
    review: RawReviewConfig,
}

impl From<RawSharedConfig> for RawValues {
    fn from(raw: RawSharedConfig) -> Self {
        Self {
            keys: raw.keys,
            ask: raw.ask,
            generate: raw.generate,
            exam: raw.exam,
            trace: raw.trace,
            ai: raw.ai,
            serve: RawServe::default(),
            log: raw.log,
            review: raw.review,
        }
    }
}

impl From<RawProfileConfig> for RawValues {
    fn from(raw: RawProfileConfig) -> Self {
        Self {
            keys: raw.keys,
            ask: raw.ask,
            generate: raw.generate,
            exam: raw.exam,
            trace: raw.trace,
            ai: raw.ai,
            serve: raw.serve,
            log: raw.log,
            review: raw.review,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawReviewConfig {
    retention: Option<f64>,
    recognize_retention: Option<f64>,
    retire_after: Option<String>,
    introduction_cooldown: Option<String>,
    short_term: Option<bool>,
    max_session: Option<usize>,
    new_cards_percent: Option<u8>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawLocalReviewConfig {
    retention: Option<f64>,
    recognize_retention: Option<f64>,
    retire_after: Option<String>,
    introduction_cooldown: Option<String>,
    short_term: Option<bool>,
    max_session: Option<usize>,
    new_cards_percent: Option<u8>,
    deadline: Option<String>,
    deadline_ramp: Option<String>,
}

#[derive(Deserialize, Default)]
struct RawLocalConfig {
    #[serde(default)]
    review: RawLocalReviewConfig,
    #[serde(default)]
    exam: RawLocalExamConfig,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawLocalExamConfig {
    effort: Option<String>,
}

impl ExamConfig {
    /// The workspace's own `alix.local.toml` may set the exam effort.
    pub fn for_workspace(self, workspace_dir: &Path) -> Self {
        let local_manifest = crate::state::UserFiles::new(workspace_dir).local_manifest();
        let Ok(text) = std::fs::read_to_string(local_manifest) else {
            return self;
        };
        let Ok(raw) = toml::from_str::<RawLocalConfig>(&text) else {
            return self;
        };
        Self {
            effort: raw
                .exam
                .effort
                .filter(|e| !e.trim().is_empty())
                .or(self.effort),
            ..self
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawAi {
    model: Option<String>,
    distractor_count: Option<usize>,
    variant_count: Option<usize>,
    keypoint_count: Option<usize>,
    timeout_secs: Option<u64>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawServe {
    port: Option<u16>,
    audience: Option<Audience>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawLog {
    max_bytes: Option<u64>,
    verbose: Option<bool>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawGenerate {
    model: Option<String>,
    timeout_secs: Option<u64>,
    idle_timeout_secs: Option<u64>,
    max_cards: Option<usize>,
    language: Option<String>,
    audience: Option<String>,
    card_style: Option<String>,
    extra: Option<String>,
    prompt: Option<String>,
    review: Option<bool>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawExam {
    model: Option<String>,
    effort: Option<String>,
    timeout_secs: Option<u64>,
    pass_threshold: Option<f64>,
    strictness: Option<String>,
    extra: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawTrace {
    model: Option<String>,
    effort: Option<String>,
    timeout_secs: Option<u64>,
    extra: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawPicker {
    up: Option<Vec<String>>,
    down: Option<Vec<String>>,
    open: Option<Vec<String>>,
    back: Option<Vec<String>>,
    filter: Option<Vec<String>>,
    depth: Option<Vec<String>>,
    recognize: Option<Vec<String>>,
    recall: Option<Vec<String>>,
    reconstruct: Option<Vec<String>>,
    cram: Option<Vec<String>>,
    confidence: Option<Vec<String>>,
    skip_introduction: Option<Vec<String>>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawBrowse {
    next: Option<Vec<String>>,
    prev: Option<Vec<String>>,
    quit: Option<Vec<String>>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawAsk {
    backend: Option<String>,
    command: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    timeout_secs: Option<u64>,
    permission_mode: Option<String>,
    allowed_tools: Option<Vec<String>>,
    source_access: Option<bool>,
    preflight_threshold: Option<u64>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawKeys {
    #[serde(default)]
    review: RawReview,
    #[serde(default)]
    picker: RawPicker,
    #[serde(default)]
    browse: RawBrowse,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawReview {
    failed: Option<Vec<String>>,
    partly: Option<Vec<String>>,
    passed: Option<Vec<String>>,
    up: Option<Vec<String>>,
    down: Option<Vec<String>>,
    reveal: Option<Vec<String>>,
    submit: Option<Vec<String>>,
    skip: Option<Vec<String>>,
    remove: Option<Vec<String>>,
    r#continue: Option<Vec<String>>,
    restart: Option<Vec<String>>,
    ask: Option<Vec<String>>,
    context: Option<Vec<String>>,
    hint: Option<Vec<String>>,
    make_note: Option<Vec<String>>,
    make_card: Option<Vec<String>>,
    quit: Option<Vec<String>>,
}

impl Config {
    pub fn from_toml(text: &str) -> Result<Self> {
        let table: toml::Table = toml::from_str(text).context("invalid config file")?;
        Self::from_table(table)
    }

    pub fn from_table(table: toml::Table) -> Result<Self> {
        let raw: RawProfileConfig = toml::Value::Table(table)
            .try_into()
            .context("invalid config file")?;
        Self::from_raw(raw.into())
    }

    fn from_shared_table(table: toml::Table) -> Result<Self> {
        let raw: RawSharedConfig = toml::Value::Table(table)
            .try_into()
            .context("invalid config file")?;
        Self::from_raw(raw.into())
    }

    fn from_raw(raw: RawValues) -> Result<Self> {
        let mut keys = Bindings::default();

        let assign = |target: &mut Vec<KeyPattern>,
                      source: Option<Vec<String>>,
                      action: &str|
         -> Result<()> {
            if let Some(list) = source {
                *target = list
                    .iter()
                    .map(|s| parse_key(s).with_context(|| format!("in binding for {action:?}")))
                    .collect::<Result<_>>()?;
            }
            Ok(())
        };

        let review = raw.keys.review;
        assign(&mut keys.failed, review.failed, "review.failed")?;
        assign(&mut keys.partly, review.partly, "review.partly")?;
        assign(&mut keys.passed, review.passed, "review.passed")?;
        assign(&mut keys.up, review.up, "review.up")?;
        assign(&mut keys.down, review.down, "review.down")?;
        assign(&mut keys.reveal, review.reveal, "review.reveal")?;
        assign(&mut keys.submit, review.submit, "review.submit")?;
        assign(&mut keys.skip, review.skip, "review.skip")?;
        assign(&mut keys.remove, review.remove, "review.remove")?;
        assign(&mut keys.cont, review.r#continue, "review.continue")?;
        assign(&mut keys.restart, review.restart, "review.restart")?;
        assign(&mut keys.ask, review.ask, "review.ask")?;
        assign(&mut keys.context, review.context, "review.context")?;
        assign(&mut keys.hint, review.hint, "review.hint")?;
        assign(&mut keys.make_note, review.make_note, "review.make_note")?;
        assign(&mut keys.make_card, review.make_card, "review.make_card")?;
        assign(&mut keys.quit, review.quit, "review.quit")?;

        let mut picker = PickerKeys::default();
        assign(&mut picker.up, raw.keys.picker.up, "picker.up")?;
        assign(&mut picker.down, raw.keys.picker.down, "picker.down")?;
        assign(&mut picker.open, raw.keys.picker.open, "picker.open")?;
        assign(&mut picker.back, raw.keys.picker.back, "picker.back")?;
        assign(&mut picker.filter, raw.keys.picker.filter, "picker.filter")?;
        assign(&mut picker.depth, raw.keys.picker.depth, "picker.depth")?;
        assign(
            &mut picker.recognize,
            raw.keys.picker.recognize,
            "picker.recognize",
        )?;
        assign(&mut picker.recall, raw.keys.picker.recall, "picker.recall")?;
        assign(
            &mut picker.reconstruct,
            raw.keys.picker.reconstruct,
            "picker.reconstruct",
        )?;
        assign(&mut picker.cram, raw.keys.picker.cram, "picker.cram")?;
        assign(
            &mut picker.confidence,
            raw.keys.picker.confidence,
            "picker.confidence",
        )?;
        assign(
            &mut picker.skip_introduction,
            raw.keys.picker.skip_introduction,
            "picker.skip_introduction",
        )?;

        let mut browse = BrowseBindings::default();
        assign(&mut browse.next, raw.keys.browse.next, "browse.next")?;
        assign(&mut browse.prev, raw.keys.browse.prev, "browse.prev")?;
        assign(&mut browse.quit, raw.keys.browse.quit, "browse.quit")?;

        check_submit(&keys.submit)?;
        check_collisions("review", REVIEW_PHASES, &keys.actions())?;
        check_collisions("browse", BROWSE_PHASES, &browse.actions())?;

        let mut ask = AskConfig::default();
        if let Some(b) = raw.ask.backend.filter(|s| !s.trim().is_empty()) {
            ask.backend = match b.trim().to_ascii_lowercase().as_str() {
                "claude" => BackendKind::Claude,
                "gemini" => BackendKind::Gemini,
                "codex" => BackendKind::Codex,
                "copilot" => BackendKind::Copilot,
                _ => bail!("invalid ask.backend {b:?}: expected claude, gemini, codex, or copilot"),
            };
        }
        if let Some(command) = raw.ask.command {
            ask.command = command;
        }
        if let Some(model) = raw.ask.model.filter(|m| !m.trim().is_empty()) {
            ask.model = Some(model);
        }
        if let Some(effort) = raw.ask.effort.filter(|e| !e.trim().is_empty()) {
            ask.effort = Some(effort);
        }
        if let Some(secs) = raw.ask.timeout_secs {
            ask.timeout_secs = secs;
        }
        if let Some(mode) = raw.ask.permission_mode {
            ask.permission_mode = mode;
        }
        if let Some(tools) = raw.ask.allowed_tools {
            ask.allowed_tools = tools;
        }
        if let Some(source_access) = raw.ask.source_access {
            ask.source_access = source_access;
        }
        if let Some(threshold) = raw.ask.preflight_threshold {
            ask.preflight_threshold = threshold;
        }

        let mut generate = GenerateDeckConfig::default();
        if let Some(model) = raw.generate.model.filter(|m| !m.trim().is_empty()) {
            generate.model = Some(model);
        }
        if let Some(secs) = raw.generate.timeout_secs {
            generate.timeout_secs = secs;
        }
        if let Some(secs) = raw.generate.idle_timeout_secs {
            generate.idle_timeout_secs = secs;
        }
        if let Some(max) = raw.generate.max_cards {
            generate.max_cards = max;
        }
        generate.language = raw.generate.language.filter(|s| !s.trim().is_empty());
        generate.audience = raw.generate.audience.filter(|s| !s.trim().is_empty());
        if let Some(style) = raw.generate.card_style.filter(|s| !s.trim().is_empty()) {
            match GenerateCardStyle::parse(&style) {
                Some(value) => generate.card_style = value,
                None => bail!(
                    "invalid generate.card_style {style:?}: expected mixed, plain, cloze, or authored-choices"
                ),
            }
        }
        generate.extra = raw.generate.extra.filter(|s| !s.trim().is_empty());
        generate.prompt = raw.generate.prompt.filter(|s| !s.trim().is_empty());
        if let Some(review) = raw.generate.review {
            generate.review = review;
        }

        let mut exam = ExamConfig::default();
        if let Some(model) = raw.exam.model.filter(|m| !m.trim().is_empty()) {
            exam.model = Some(model);
        }
        exam.effort = raw.exam.effort.filter(|e| !e.trim().is_empty());
        if let Some(secs) = raw.exam.timeout_secs {
            exam.timeout_secs = secs;
        }
        if let Some(t) = raw.exam.pass_threshold {
            exam.pass_threshold = t;
        }
        if let Some(s) = raw.exam.strictness.filter(|s| !s.trim().is_empty()) {
            match Strictness::parse(s.trim()) {
                Some(v) => exam.strictness = v,
                None => {
                    bail!("invalid exam.strictness {s:?}: expected strict, balanced, or lenient")
                }
            }
        }
        exam.extra = raw.exam.extra.filter(|s| !s.trim().is_empty());

        let mut trace = TraceConfig::default();
        if let Some(model) = raw.trace.model.filter(|m| !m.trim().is_empty()) {
            trace.model = Some(model);
        }
        if let Some(effort) = raw.trace.effort.filter(|e| !e.trim().is_empty()) {
            trace.effort = Some(effort);
        }
        if let Some(secs) = raw.trace.timeout_secs {
            trace.timeout_secs = secs;
        }
        trace.extra = raw.trace.extra.filter(|s| !s.trim().is_empty());

        let mut ai = AiConfig::default();
        if let Some(model) = raw.ai.model.filter(|m| !m.trim().is_empty()) {
            ai.model = Some(model);
        }
        if let Some(count) = raw.ai.distractor_count {
            ai.distractor_count = count;
        }
        if let Some(count) = raw.ai.variant_count {
            ai.variant_count = count;
        }
        if let Some(count) = raw.ai.keypoint_count {
            ai.keypoint_count = count;
        }
        if let Some(secs) = raw.ai.timeout_secs {
            ai.timeout_secs = secs;
        }

        let mut serve = ServeConfig::default();
        if let Some(port) = raw.serve.port {
            serve.port = port;
        }
        if let Some(audience) = raw.serve.audience {
            serve.audience = audience;
        }

        let mut log = LogConfig::default();
        if let Some(max_bytes) = raw.log.max_bytes {
            if max_bytes == 0 {
                bail!("log.max_bytes must be positive");
            }
            log.max_bytes = max_bytes;
        }
        if let Some(verbose) = raw.log.verbose {
            log.verbose = verbose;
        }

        let mut review = ReviewConfig::default();
        if let Some(retention) = raw.review.retention {
            review.retention = retention.clamp(MIN_RETENTION, MAX_RETENTION);
        }
        if let Some(r) = raw.review.recognize_retention {
            review.recognize_retention = r.clamp(MIN_RETENTION, MAX_RETENTION);
        }
        if let Some(retire_after) = raw.review.retire_after {
            review.retire_after_days =
                parse_retire_after(&retire_after).context("in [review] retire_after")?;
        }
        if let Some(cooldown) = raw.review.introduction_cooldown {
            review.introduction_cooldown_ms = parse_introduction_cooldown(&cooldown)
                .context("in [review] introduction_cooldown")?;
        }
        if let Some(short_term) = raw.review.short_term {
            review.short_term = short_term;
        }
        review.max_session = raw.review.max_session;
        review.new_cards_percent = raw.review.new_cards_percent.map(|n| n.min(100));

        Ok(Self {
            keys,
            picker,
            browse,
            ask,
            generate,
            exam,
            trace,
            ai,
            serve,
            log,
            review,
        })
    }

    pub fn load_profile_in(config_folder: &Path, name: &str) -> Result<Self> {
        validate_profile_name(name)?;
        let shared_path = shared_file_in(config_folder);
        let profile_path = profile_file_in(config_folder, name);
        let shared = if path_is_present(&shared_path)? {
            Some(read_config_table(&shared_path)?)
        } else {
            None
        };
        let profile = read_config_table(&profile_path)?;
        Self::from_profile_tables(&shared_path, shared, &profile_path, name, profile)
            .map(|(config, _)| config)
    }

    fn from_profile_tables(
        shared_path: &Path,
        shared: Option<toml::Table>,
        profile_path: &Path,
        name: &str,
        profile: toml::Table,
    ) -> Result<(Self, PathBuf)> {
        let shared_exists = shared.is_some();
        let shared = shared.unwrap_or_default();
        Self::from_shared_table(shared.clone())
            .with_context(|| format!("in {}", shared_path.display()))?;
        let raw_profile: RawProfileConfig = toml::Value::Table(profile.clone())
            .try_into()
            .with_context(|| format!("in {}", profile_path.display()))?;
        let decks_root = raw_profile.decks_root.with_context(|| {
            format!(
                "profile `{name}` in {} has no `decks_root`",
                profile_path.display()
            )
        })?;
        let decks_root = expand_profile_decks_root(&decks_root)
            .with_context(|| format!("profile `{name}` in {}", profile_path.display()))?;
        if !decks_root.is_absolute() {
            bail!(
                "profile `{name}` in {}: `decks_root` must be an absolute path",
                profile_path.display()
            );
        }
        refuse_workspace_as_decks_root(&decks_root)
            .with_context(|| format!("profile `{name}` in {}", profile_path.display()))?;
        Self::from_table(profile.clone())
            .with_context(|| format!("in {}", profile_path.display()))?;

        let merged = merge_tables(shared, profile);
        let context = if shared_exists {
            format!(
                "in {} and {}",
                shared_path.display(),
                profile_path.display()
            )
        } else {
            format!("in {}", profile_path.display())
        };
        let config = Self::from_table(merged).with_context(|| context)?;
        Ok((config, decks_root))
    }

    pub fn load_profile(name: &str) -> Result<Self> {
        let config_folder = directories::ProjectDirs::from("", "", "alix")
            .context("cannot determine the alix config folder")?
            .config_dir()
            .to_path_buf();
        Self::load_profile_in(&config_folder, name)
    }
}

pub fn refuse_workspace_as_decks_root(decks_root: &Path) -> Result<()> {
    if crate::workspace::has_manifest(decks_root) {
        bail!(
            "a decks root cannot itself be a workspace; use the folder above `{}`",
            decks_root.display()
        );
    }
    Ok(())
}

pub fn refuse_decks_root_as_workspace(decks_root: &Path, path: &Path) -> Result<()> {
    let resolved = resolve_ownership_path(path)
        .with_context(|| format!("cannot resolve `{}`", path.display()))?;
    let root_written = normalize_written_path(&absolute_path(decks_root)?);
    let root_canonical = canonical_profile_folder(decks_root)
        .with_context(|| format!("cannot resolve decks root `{}`", decks_root.display()))?;
    if resolved.written == root_written || resolved.canonical == root_canonical {
        bail!(
            "`{}` is a decks root; a workspace is a folder below the decks root",
            path.display()
        );
    }
    Ok(())
}

fn read_config_table(path: &Path) -> Result<toml::Table> {
    #[cfg(test)]
    CONFIG_READ_COUNTS.with(|counts| {
        *counts.borrow_mut().entry(path.to_path_buf()).or_default() += 1;
    });
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("cannot read config file {}", path.display()))?;
    toml::from_str(&text).with_context(|| format!("in {}", path.display()))
}

#[cfg(test)]
thread_local! {
    static CONFIG_READ_COUNTS: std::cell::RefCell<std::collections::BTreeMap<PathBuf, usize>> =
        const { std::cell::RefCell::new(std::collections::BTreeMap::new()) };
    static PATH_RESOLUTION_COUNTS: std::cell::RefCell<std::collections::BTreeMap<PathBuf, usize>> =
        const { std::cell::RefCell::new(std::collections::BTreeMap::new()) };
}

#[cfg(test)]
fn take_config_read_counts() -> std::collections::BTreeMap<PathBuf, usize> {
    CONFIG_READ_COUNTS.with(|counts| std::mem::take(&mut *counts.borrow_mut()))
}

#[cfg(test)]
fn take_path_resolution_counts() -> std::collections::BTreeMap<PathBuf, usize> {
    PATH_RESOLUTION_COUNTS.with(|counts| std::mem::take(&mut *counts.borrow_mut()))
}

fn merge_tables(mut shared: toml::Table, profile: toml::Table) -> toml::Table {
    for (key, profile_value) in profile {
        match (shared.get_mut(&key), profile_value) {
            (Some(toml::Value::Table(shared_table)), toml::Value::Table(profile_table)) => {
                *shared_table = merge_tables(std::mem::take(shared_table), profile_table);
            }
            (_, profile_value) => {
                shared.insert(key, profile_value);
            }
        }
    }
    shared
}

pub fn default_config_path() -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", "alix").map(|dirs| dirs.config_dir().join("config.toml"))
}

pub fn shared_file_in(config_folder: &Path) -> PathBuf {
    config_folder.join("config.toml")
}

pub fn profile_file_in(config_folder: &Path, name: &str) -> PathBuf {
    config_folder.join("profiles").join(format!("{name}.toml"))
}

/// The directory holding launch-profile configs: `<config-dir>/profiles`.
pub fn profiles_dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", "alix").map(|dirs| dirs.config_dir().join("profiles"))
}

pub const RESERVED_PROFILE_NAMES: [&str; 6] =
    ["add", "list", "rename", "remove", "pair", "default"];

pub fn validate_profile_name(name: &str) -> Result<()> {
    if name.is_empty() || name.contains(['/', '\\', '.', ':']) {
        bail!("a profile name cannot be empty or contain `/`, `\\`, `.`, or `:`");
    }
    if RESERVED_PROFILE_NAMES.contains(&name) {
        bail!(
            "`{name}` is a reserved profile command; pick another name (reserved: {})",
            RESERVED_PROFILE_NAMES.join(", ")
        );
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileFolder {
    pub name: String,
    pub folder: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileFolderConflict {
    pub first: ProfileFolder,
    pub second: ProfileFolder,
}

#[derive(Clone, Debug)]
pub struct ProfileSelection {
    pub name: String,
    pub decks_root: PathBuf,
    pub config: Config,
    pub config_files: Vec<PathBuf>,
}

pub fn path_is_present(path: &Path) -> Result<bool> {
    path.try_exists()
        .with_context(|| format!("cannot check whether {} exists", path.display()))
}

pub fn path_is_file(path: &Path) -> Result<bool> {
    match std::fs::metadata(path) {
        Ok(metadata) => Ok(metadata.is_file()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("cannot check {}", path.display())),
    }
}

fn profile_paths_in(config_folder: &Path) -> Result<Vec<PathBuf>> {
    let dir = config_folder.join("profiles");
    if !path_is_present(&dir)? {
        return Ok(Vec::new());
    }
    let mut paths = Vec::new();
    for entry in
        std::fs::read_dir(&dir).with_context(|| format!("cannot read {}", dir.display()))?
    {
        let path = entry?.path();
        if path
            .extension()
            .is_some_and(|extension| extension == "toml")
            && path_is_file(&path)?
        {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

pub fn profiles_exist_in(config_folder: &Path) -> Result<bool> {
    Ok(!profile_paths_in(config_folder)?.is_empty())
}

fn selection_in(config_folder: &Path, name: &str) -> Result<ProfileSelection> {
    validate_profile_name(name)?;
    let profile_file = profile_file_in(config_folder, name);
    if !path_is_present(&profile_file)? {
        bail!("no profile `{name}` (looked in {})", profile_file.display());
    }
    let shared_file = shared_file_in(config_folder);
    let shared = if path_is_present(&shared_file)? {
        Some(read_config_table(&shared_file)?)
    } else {
        None
    };
    let profile = read_config_table(&profile_file)?;
    selection_from_tables(
        config_folder,
        name.to_string(),
        profile_file,
        shared,
        profile,
    )
}

fn selection_from_tables(
    config_folder: &Path,
    name: String,
    profile_file: PathBuf,
    shared: Option<toml::Table>,
    profile: toml::Table,
) -> Result<ProfileSelection> {
    let shared_file = shared_file_in(config_folder);
    let (config, decks_root) =
        Config::from_profile_tables(&shared_file, shared, &profile_file, &name, profile)?;
    let mut config_files = Vec::new();
    if path_is_present(&shared_file)? {
        config_files.push(shared_file);
    }
    config_files.push(profile_file);
    Ok(ProfileSelection {
        name,
        decks_root,
        config,
        config_files,
    })
}

pub fn profile_folders_for_diagnosis_in(
    config_folder: &Path,
) -> Result<(Vec<ProfileFolder>, Vec<String>)> {
    let shared_file = shared_file_in(config_folder);
    let shared = match path_is_present(&shared_file) {
        Ok(true) => match read_config_table(&shared_file) {
            Ok(table) => Some(table),
            Err(error) => return Ok((Vec::new(), vec![format!("{error:#}")])),
        },
        Ok(false) => None,
        Err(error) => return Ok((Vec::new(), vec![format!("{error:#}")])),
    };
    let mut folders = Vec::new();
    let mut errors = Vec::new();
    for profile_file in profile_paths_in(config_folder)? {
        let name = profile_file
            .file_stem()
            .and_then(|name| name.to_str())
            .context("a profile filename is not valid UTF-8")?
            .to_string();
        let selection = validate_profile_name(&name)
            .and_then(|()| read_config_table(&profile_file))
            .and_then(|profile| {
                selection_from_tables(
                    config_folder,
                    name.clone(),
                    profile_file.clone(),
                    shared.clone(),
                    profile,
                )
            });
        match selection {
            Ok(selection) => folders.push(ProfileFolder {
                name,
                folder: selection.decks_root,
            }),
            Err(error) => {
                let error = format!("{error:#}");
                if !errors.contains(&error) {
                    errors.push(error);
                }
            }
        }
    }
    Ok((folders, errors))
}

fn profile_selections_in(config_folder: &Path) -> Result<Vec<ProfileSelection>> {
    let profile_paths = profile_paths_in(config_folder)?;
    if profile_paths.is_empty() {
        return Ok(Vec::new());
    }
    let shared_file = shared_file_in(config_folder);
    let shared = if path_is_present(&shared_file)? {
        Some(read_config_table(&shared_file)?)
    } else {
        None
    };
    profile_paths
        .into_iter()
        .map(|profile_file| {
            let name = profile_file
                .file_stem()
                .and_then(|name| name.to_str())
                .context("a profile filename is not valid UTF-8")?
                .to_string();
            let profile = read_config_table(&profile_file)?;
            selection_from_tables(config_folder, name, profile_file, shared.clone(), profile)
        })
        .collect()
}

fn absolute_path(path: &Path) -> Result<PathBuf> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        Ok(std::env::current_dir()
            .context("cannot determine the current directory")?
            .join(path))
    }
}

fn normalize_written_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            _ => normalized.push(component.as_os_str()),
        }
    }
    normalized
}

struct ResolvedOwnershipPath {
    written: PathBuf,
    canonical: PathBuf,
}

fn resolve_ownership_path(path: &Path) -> Result<ResolvedOwnershipPath> {
    Ok(ResolvedOwnershipPath {
        written: normalize_written_path(&absolute_path(path)?),
        canonical: canonical_profile_folder(path)?,
    })
}

fn resolved_path_is_in_decks_root(path: &ResolvedOwnershipPath, decks_root: &Path) -> Result<bool> {
    let root_written = normalize_written_path(&absolute_path(decks_root)?);
    let root_canonical = canonical_profile_folder(decks_root)
        .with_context(|| format!("cannot resolve decks root `{}`", decks_root.display()))?;
    Ok(path.written.starts_with(root_written) || path.canonical.starts_with(root_canonical))
}

pub fn path_is_in_decks_root(decks_root: &Path, path: &Path) -> Result<bool> {
    let path = resolve_ownership_path(path)
        .with_context(|| format!("cannot resolve `{}`", path.display()))?;
    resolved_path_is_in_decks_root(&path, decks_root)
}

fn owning_profile_index(selections: &[ProfileSelection], path: &Path) -> Result<Option<usize>> {
    if selections.is_empty() {
        return Ok(None);
    }
    let resolved = resolve_ownership_path(path)
        .with_context(|| format!("cannot resolve `{}`", path.display()))?;
    let mut owners = Vec::new();
    for (index, selection) in selections.iter().enumerate() {
        let name = &selection.name;
        if resolved_path_is_in_decks_root(&resolved, &selection.decks_root).with_context(|| {
            format!(
                "cannot compare decks root for profile `{name}` with `{}`",
                path.display()
            )
        })? {
            owners.push(index);
        }
    }
    match owners.as_slice() {
        [] => Ok(None),
        [owner] => Ok(Some(*owner)),
        [first, second, ..] => {
            let first = &selections[*first].name;
            let second = &selections[*second].name;
            bail!(
                "`{}` belongs to overlapping profiles `{first}` and `{second}`",
                path.display()
            )
        }
    }
}

pub fn unowned_path_error(path: &Path, profiles_exist: bool) -> anyhow::Error {
    let add = format!(
        "`alix profile add <name> --decks-root {}`",
        suggested_decks_root(path).display()
    );
    let remedy = if profiles_exist {
        format!(
            "either create a profile for it: {add}\nor move it into a decks root (`alix profile list` shows them)"
        )
    } else {
        format!("create a profile for it: {add}")
    };
    anyhow::anyhow!(
        "`{}` is not inside any profile's decks root\n{remedy}",
        path.display()
    )
}

fn suggested_decks_root(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let folder = if absolute.is_dir() {
        absolute
    } else {
        absolute
            .parent()
            .map_or_else(|| absolute.clone(), Path::to_path_buf)
    };
    let workspace = if crate::workspace::has_manifest(&folder) {
        Some(folder.clone())
    } else {
        crate::workspace::root_for_member_dir(&folder)
    };
    workspace
        .and_then(|workspace| workspace.parent().map(Path::to_path_buf))
        .unwrap_or(folder)
}

pub fn owning_profile_in(config_folder: &Path, path: &Path) -> Result<Option<String>> {
    let selections = profile_selections_in(config_folder)?;
    Ok(owning_profile_index(&selections, path)?.map(|index| selections[index].name.clone()))
}

pub fn select_profiles_for_paths_in(
    config_folder: &Path,
    paths: &[&Path],
) -> Result<Vec<ProfileSelection>> {
    let selections = profile_selections_in(config_folder)?;
    paths
        .iter()
        .map(|path| {
            let Some(owner) = owning_profile_index(&selections, path)? else {
                return Err(unowned_path_error(path, !selections.is_empty()));
            };
            Ok(selections[owner].clone())
        })
        .collect()
}

pub fn select_profile_for_doctor_file_in(
    config_folder: &Path,
    flag: Option<&str>,
    path: &Path,
) -> Result<Option<ProfileSelection>> {
    if let Some(name) = flag {
        let profile_file = profile_file_in(config_folder, name);
        if !path_is_present(&profile_file)? {
            bail!("no profile `{name}` (looked in {})", profile_file.display());
        }
    }
    let selections = profile_selections_in(config_folder)?;
    if let Some(owner) = owning_profile_index(&selections, path)? {
        let owner_name = &selections[owner].name;
        if let Some(flag) = flag
            && flag != owner_name
        {
            bail!("`{}` belongs to profile `{owner_name}`", path.display());
        }
        return Ok(Some(selections[owner].clone()));
    }
    Ok(flag.and_then(|name| {
        selections
            .into_iter()
            .find(|selection| selection.name == name)
    }))
}

pub fn select_profile_in(
    config_folder: &Path,
    flag: Option<&str>,
    path: Option<&Path>,
) -> Result<ProfileSelection> {
    if let Some(name) = flag {
        let profile_file = profile_file_in(config_folder, name);
        if !path_is_present(&profile_file)? {
            bail!("no profile `{name}` (looked in {})", profile_file.display());
        }
    }
    if let Some(path) = path {
        let selections = profile_selections_in(config_folder)?;
        let Some(owner) = owning_profile_index(&selections, path)? else {
            return Err(unowned_path_error(path, !selections.is_empty()));
        };
        let owner_name = &selections[owner].name;
        if let Some(flag) = flag
            && flag != owner_name
        {
            bail!("`{}` belongs to profile `{owner_name}`", path.display());
        }
        return selections
            .into_iter()
            .nth(owner)
            .context("the owning profile vanished during selection");
    }
    if let Some(name) = flag {
        return selection_in(config_folder, name);
    }
    let marker = config_folder.join("profiles/default");
    if path_is_present(&marker)? {
        let name = std::fs::read_to_string(&marker)
            .with_context(|| format!("cannot read {}", marker.display()))?;
        let name = name.trim();
        if !name.is_empty() && path_is_present(&profile_file_in(config_folder, name))? {
            return selection_in(config_folder, name);
        }
    }
    bail!("no default profile; set one with `alix profile default <name>`")
}

pub fn select_profile_from_hint_in(
    config_folder: &Path,
    flag: Option<&str>,
    hint: &Path,
) -> Result<ProfileSelection> {
    if let Some(name) = flag {
        let profile_file = profile_file_in(config_folder, name);
        if !path_is_present(&profile_file)? {
            bail!("no profile `{name}` (looked in {})", profile_file.display());
        }
    }
    let mut selections = profile_selections_in(config_folder)?;
    if let Some(owner) = owning_profile_index(&selections, hint)? {
        let owner_name = &selections[owner].name;
        if let Some(flag) = flag
            && flag != owner_name
        {
            bail!("`{}` belongs to profile `{owner_name}`", hint.display());
        }
        return Ok(selections.remove(owner));
    }
    let name = match flag {
        Some(name) => name.to_string(),
        None => {
            let marker = config_folder.join("profiles/default");
            if !path_is_present(&marker)? {
                bail!("no default profile; set one with `alix profile default <name>`");
            }
            let name = std::fs::read_to_string(&marker)
                .with_context(|| format!("cannot read {}", marker.display()))?;
            let name = name.trim();
            if name.is_empty() || !path_is_present(&profile_file_in(config_folder, name))? {
                bail!("no default profile; set one with `alix profile default <name>`");
            }
            name.to_string()
        }
    };
    selections
        .into_iter()
        .find(|selection| selection.name == name)
        .with_context(|| format!("no profile `{name}`"))
}

/// For `doctor` after normal selection failed: the returned settings are
/// the built-in defaults, never the profile's.
pub fn select_profile_for_diagnosis_in(
    config_folder: &Path,
    flag: Option<&str>,
) -> Result<ProfileSelection> {
    let name = match flag {
        Some(name) => name.to_string(),
        None => {
            let marker = config_folder.join("profiles/default");
            let name = std::fs::read_to_string(&marker)
                .with_context(|| format!("cannot read {}", marker.display()))?;
            let name = name.trim();
            if name.is_empty() {
                bail!("no default profile; set one with `alix profile default <name>`");
            }
            name.to_string()
        }
    };
    validate_profile_name(&name)?;
    let profile_file = profile_file_in(config_folder, &name);
    if !path_is_present(&profile_file)? {
        if flag.is_none() {
            bail!("no default profile; set one with `alix profile default <name>`");
        }
        bail!("no profile `{name}` (looked in {})", profile_file.display());
    }
    let table = read_config_table(&profile_file)?;
    let decks_root = table
        .get("decks_root")
        .and_then(toml::Value::as_str)
        .with_context(|| {
            format!(
                "profile `{name}` in {} has no `decks_root`",
                profile_file.display()
            )
        })?;
    let decks_root = expand_profile_decks_root(decks_root)
        .ok()
        .filter(|root| root.is_absolute())
        .unwrap_or_else(|| PathBuf::from(decks_root));
    let config = Config::default();
    let shared_file = shared_file_in(config_folder);
    let mut config_files = Vec::new();
    if path_is_present(&shared_file)? {
        config_files.push(shared_file);
    }
    config_files.push(profile_file);
    Ok(ProfileSelection {
        name,
        decks_root,
        config,
        config_files,
    })
}

pub fn select_profile(flag: Option<&str>, path: Option<&Path>) -> Result<ProfileSelection> {
    let config_folder = directories::ProjectDirs::from("", "", "alix")
        .context("cannot determine the alix config folder")?
        .config_dir()
        .to_path_buf();
    select_profile_in(&config_folder, flag, path)
}

fn canonical_profile_folder(path: &Path) -> Result<PathBuf> {
    #[cfg(test)]
    PATH_RESOLUTION_COUNTS.with(|counts| {
        *counts.borrow_mut().entry(path.to_path_buf()).or_default() += 1;
    });
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .context("cannot determine the current directory")?
            .join(path)
    };
    let mut ancestor = absolute.as_path();
    let mut missing = Vec::new();
    while !ancestor.exists() {
        let name = ancestor
            .file_name()
            .with_context(|| format!("cannot resolve path `{}`", path.display()))?;
        missing.push(name.to_os_string());
        ancestor = ancestor
            .parent()
            .with_context(|| format!("cannot resolve path `{}`", path.display()))?;
    }

    let mut canonical = ancestor.canonicalize()?;
    for component in missing.into_iter().rev() {
        canonical.push(component);
    }
    Ok(canonical)
}

pub fn profile_folder_conflicts(profiles: &[ProfileFolder]) -> Result<Vec<ProfileFolderConflict>> {
    let mut canonical = Vec::with_capacity(profiles.len());
    for profile in profiles {
        let folder = canonical_profile_folder(&profile.folder).with_context(|| {
            format!(
                "cannot resolve decks root `{}` for profile `{}`",
                profile.folder.display(),
                profile.name
            )
        })?;
        canonical.push((profile, folder));
    }

    let mut conflicts = Vec::new();
    for (index, (first, first_folder)) in canonical.iter().enumerate() {
        for (second, second_folder) in &canonical[index + 1..] {
            if first_folder.starts_with(second_folder) || second_folder.starts_with(first_folder) {
                conflicts.push(ProfileFolderConflict {
                    first: (*first).clone(),
                    second: (*second).clone(),
                });
            }
        }
    }
    Ok(conflicts)
}

pub fn default_decks_root() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|dirs| dirs.home_dir().join("decks"))
}

pub fn expand_decks_root_tilde(path: &Path, home: Option<&Path>) -> Result<PathBuf> {
    let expanded = match path.to_str() {
        Some("~") => home
            .map(Path::to_path_buf)
            .context("cannot expand `~`: the home folder is unavailable")?,
        Some(text) if text.starts_with("~/") => {
            let rest = text[2..].trim_start_matches(['/', '\\']);
            home.map(|home| home.join(rest))
                .context("cannot expand `~`: the home folder is unavailable")?
        }
        Some(text) if text.starts_with('~') => {
            bail!("`~<user>` is not supported; give the full path");
        }
        _ => path.to_path_buf(),
    };
    if expanded
        .components()
        .any(|component| component == Component::ParentDir)
    {
        bail!("a decks root cannot contain `..`");
    }
    Ok(expanded)
}

fn expand_profile_decks_root(path: &str) -> Result<PathBuf> {
    let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
    expand_decks_root_tilde(Path::new(path), home.as_deref())
}

/// Retention is clamped to a sane FSRS band; outside it the schedule degenerates.
const MIN_RETENTION: f64 = 0.70;
const MAX_RETENTION: f64 = 0.99;

fn parse_retire_after(s: &str) -> Result<Option<u32>> {
    let s = s.trim();
    if s.eq_ignore_ascii_case("never") {
        return Ok(None);
    }
    let split = s.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(s.len());
    let (num, unit) = s.split_at(split);
    let Ok(n) = num.trim().parse::<u32>() else {
        bail!("invalid retire_after {s:?}: expected e.g. \"1y\", \"2w\", \"30d\", or \"never\"");
    };
    if n == 0 {
        bail!("retire_after must be positive or \"never\"");
    }
    let days = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "d" => n,
        "w" => n.saturating_mul(7),
        "m" => n.saturating_mul(30),
        "y" => n.saturating_mul(365),
        other => {
            bail!("invalid retire_after unit {other:?}: expected d, w, m, or y (or \"never\")")
        }
    };
    Ok(Some(days))
}

fn parse_introduction_cooldown(s: &str) -> Result<u64> {
    let s = s.trim();
    let split = s.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(s.len());
    let (num, unit) = s.split_at(split);
    let Ok(n) = num.trim().parse::<u64>() else {
        bail!("invalid introduction_cooldown {s:?}: expected e.g. \"90s\", \"5m\", or \"1h\"");
    };
    let ms = match unit.trim().to_ascii_lowercase().as_str() {
        "s" => n.saturating_mul(1000),
        "" | "m" => n.saturating_mul(60 * 1000),
        "h" => n.saturating_mul(60 * 60 * 1000),
        other => {
            bail!("invalid introduction_cooldown unit {other:?}: expected s, m, or h")
        }
    };
    Ok(ms)
}

fn parse_ramp_days(s: &str) -> Result<u32> {
    let s = s.trim();
    let split = s.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(s.len());
    let (num, unit) = s.split_at(split);
    let Ok(n) = num.trim().parse::<u32>() else {
        bail!("invalid deadline_ramp {s:?}: expected e.g. \"14d\", \"2w\", or \"0\"");
    };
    match unit.trim().to_ascii_lowercase().as_str() {
        "" | "d" => Ok(n),
        "w" => Ok(n.saturating_mul(7)),
        other => bail!("invalid deadline_ramp unit {other:?}: expected d or w"),
    }
}

pub fn local_review_lint(dir: &Path) -> Vec<String> {
    let path = crate::state::UserFiles::new(dir).local_manifest();
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) => return Vec::new(),
    };
    let raw: RawLocalConfig = match toml::from_str(&text) {
        Ok(r) => r,
        // A parse failure silently dropped the whole overlay (deadline included)
        // and said nothing. Surface it; serde's unknown-field message already
        // lists the valid keys.
        Err(e) => {
            return vec![format!("{LOCAL_MANIFEST} could not be parsed: {e}")];
        }
    };

    let mut complaints = Vec::new();

    if let Some(date) = &raw.review.deadline
        && let Err(e) = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
    {
        complaints.push(format!(
            "deadline = {date:?}: invalid date (expected YYYY-MM-DD). {e}"
        ));
    }

    if let Some(ramp) = &raw.review.deadline_ramp
        && let Err(e) = parse_ramp_days(ramp)
    {
        complaints.push(format!("deadline_ramp = {ramp:?}: {e}"));
    }

    complaints
}

pub fn default_config_toml() -> &'static str {
    r#"# alix configuration.
#
# Every option below is shown commented out at its default value, as a
# reference. Uncomment a line and edit it to override that default; lines you
# leave commented keep the built-in default, so improvements to the defaults
# in newer versions still reach you. Keep the section headers ([keys.review],
# [keys.picker], [keys.browse], [ask], [generate], [exam], [trace], [ai],
# [log]) so an uncommented line lands in the right section.
#
# Keys are written as a single character ("j"), a special key name
# ("space", "enter", "tab", "esc", "backspace"), or either with a "ctrl-"
# prefix ("ctrl-s"). The first key of each list is shown in the footer. An
# empty list leaves the action without a key; its button still works.
#
# Note: while you are typing an answer (typing and typeline mode), plain
# character bindings are ignored so they cannot shadow text input; use
# ctrl-/special keys for skip and quit.

# Review key bindings (flip / typing / typeline / choice modes).
[keys.review]
# failed = ["1", "f"]           # self-graded: grade as failed (reset)
# partly = ["2", "p"]           # self-graded: grade as partly (FSRS Hard, still a pass)
# passed = ["3", "n"]           # self-graded: grade as passed (advance)
# up = ["k"]                    # move to the previous choice or line
# down = ["j"]                  # move to the next choice or line
# reveal = ["space", "enter"]   # flip mode: show the answer
# submit = ["enter"]            # submit a typed answer, a line, or a multi-choice selection
# skip = []                     # requeue the current card without grading
# remove = []                   # delete the card from the deck file
# continue = ["space", "enter"] # move on from an answered card
# restart = ["r"]               # start a new session from the summary screen
# ask = ["a"]                   # ask the tutor about an answered card
# context = ["c"]               # open the card's topic drawer
# hint = ["i"]                  # show the card's next hint
# make_note = ["ctrl-s"]        # ask view: condense the conversation into a note
# make_card = ["ctrl-d"]        # ask view: distill the conversation into a card
# quit = ["esc"]                # leave the session

# Navigation keys for the deck picker (Vim-style by default). The arrow keys,
# Enter (open) and Esc (back) always work regardless of these; jumping to the
# first/last row is fixed at g / G / Home / End (like [keys.browse]).
[keys.picker]
# up = ["k"]                    # move up
# down = ["j"]                  # move down
# open = ["l"]                  # open the focused row
# back = ["h"]                  # step back / cancel
# filter = ["/", "ctrl-f"]      # start filtering
# depth = ["v"]                 # open the focused deck's depth menu (Esc closes it too)
# recognize = ["1"]             # with the menu open, start at that depth;
# recall = ["2"]                #   Enter always starts the highlighted
# reconstruct = ["3"]           #   (last-used) one
# cram = ["c"]                  # toggle the menu's cram tick-box (serve not-yet-due cards too)
# confidence = ["f"]            # toggle the menu's confidence tick-box (ask Sure/Unsure)
# skip_introduction = ["s"]     # toggle the menu's skip-intro tick-box (grade new cards at once)

# Key bindings for the read-only Browse overlay (b in the picker). Jumping to the first
# and last card is fixed to g / G / Home / End, and the arrow keys always
# move next/previous; these are configurable:
[keys.browse]
# next = ["l", "n", "space"]    # next card
# prev = ["h", "p"]             # previous card
# quit = ["q", "esc"]           # leave the browser (Backspace always leaves too)

# Settings for the tutor integration. Questions are sent to the
# command below together with the card as context.
[ask]
# backend = "claude"            # AI CLI backend: claude | gemini | codex | copilot
# command = "claude"            # executable to run
# model = ""                    # --model override; empty = the CLI's default
# effort = ""                   # --effort: low|medium|high|xhigh|max; empty = CLI default
# timeout_secs = 120            # give up waiting after this many seconds
# Permission mode for the headless CLI. "dontAsk" silently denies any tool
# not listed below — no interactive prompt (which would hang -p mode).
# Other values: "bypassPermissions" (allow everything; unsafe), "default"
# (prompts, so it hangs headless). Empty omits the flag.
# permission_mode = "dontAsk"
# Tools the assistant may use. With "dontAsk" this is an exclusive
# allowlist; the defaults let it consult deck links but nothing else.
# allowed_tools = ["WebFetch", "WebSearch"]
# Let the tutor READ the local `cite:` root a card's `at:` locator names with
# Read/Glob/Grep to verify its answer instead of relying on memory. An `at:`
# citation never grants access by itself. Off by default
# because this can expose local files to a possibly LAN-served tutor; enable it
# only on a machine and network you trust.
# source_access = false
# Pre-flight size guard: warn and confirm before spending a large model call on
# a local source tree bigger than this many bytes (0 = always proceed silently).
# preflight_threshold = 5000000

# AI deck generation (`alix deck generate <source>`). Reuses the [ask] command,
# permission mode and tool allowlist (WebFetch reads the page).
[generate]
# model = ""                    # --model override; empty = use [ask] / CLI default
# timeout_secs = 3600           # maximum absolute limit for one generation call
# idle_timeout_secs = 300       # structured idle / unstructured absolute fallback; 0 disables
# max_cards = 100               # soft ceiling on cards per deck (exceeding warns, never truncates)
# language = ""                 # output language; empty = follow the source
# audience = ""                 # intended learner, e.g. "new Rust programmers"
# card_style = "mixed"          # mixed | plain | cloze | authored-choices
# extra = ""                    # extra guidance appended to the prompt
# prompt = ""                   # override; supports {url}, {source}, {max_cards}, {card_format}
# review = false                # run a second pass to drop redundant cards (--review)

# AI exam. Generates open understanding questions from the deck's frozen
# sources (`alix deck source add`), then grades typed answers; passing marks
# the deck "mastered" and unlocks its dependents. Reuses the [ask] command.
[exam]
# model = ""                    # --model override; empty = use [ask] / CLI default
# effort = ""                   # --effort for writing questions; a workspace's alix.local.toml may override it
# timeout_secs = 3600           # writing questions at a high effort takes many minutes
# pass_threshold = 1.0          # fraction of questions that must fully pass (1.0 = all)
# strictness = "balanced"       # answer grading: strict | balanced | lenient
# extra = ""                    # extra guidance appended to question generation

# Trace building (`alix deck generate <trace-stub>` / `--trace`). Explores the
# deck's first `cite:` root, local or URL, to discover the path and writes the
# checkpoints back. Reuses the [ask] command, but runs with read-only tools
# (Read/Glob/Grep with a local root as the working directory, plus WebFetch for
# a URL root), never a write or shell tool.
[trace]
# model = ""                    # empty = each backend's strong model (Claude: opus), then [ask] / CLI default
# effort = "high"               # default; --effort: low|medium|high|xhigh|max
# timeout_secs = 600            # exploring a source is the slowest call
# extra = ""                    # extra guidance appended to the build prompt

# AI deck augmentation (`alix deck augment <deck>`). Generates choice-mode
# distractors (and notes) into that deck's augmentation document; review reads
# them. Reuses the [ask] command; generation is a tool-free text call.
[ai]
# model = ""                    # --model override; empty = use [ask] / CLI default
# distractor_count = 3          # wrong options generated per choice card
# variant_count = 4             # reworded question variants generated per card
# keypoint_count = 5            # max key points per card (explain-mode checklist)
# timeout_secs = 300            # a whole-deck batch is a big call; wait this long

# The always-on local server log. `--log` adds verbose records and mirrors the
# selected targets to stderr for a developer watching the terminal.
[log]
# max_bytes = 5242880           # cap for each of the current and rolled files
# verbose = false               # also record verbose targets such as HTTP timings

# Review pacing (how the FSRS scheduler paces you). Personal — a workspace can
# override these in its own alix.local.toml (which is never shared).
[review]
# retention = 0.9               # FSRS target retrievability (0.70–0.99); higher = shorter intervals
# recognize_retention = 0.85    # lower target for choice-mode recognition reviews
# retire_after = "1y"           # a card rests once its interval reaches this ("2w", "6m", "30d", or "never")
# introduction_cooldown = "5m"       # settle gap before a new card's first quiz, and the same-card retry floor ("90s", "10m"; "0" = none)
# short_term = true             # FSRS's same-day learning steps; false graduates a card on its first pass
# max_session = 10              # cards a single sitting serves (--session overrides per instance)
# new_cards_percent = 30        # new-card share of max_session; the rest are due cards (each pool backfills the other)
"#
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_profile_fixture(
        config_folder: &Path,
        shared: Option<&str>,
        name: &str,
        profile: &str,
    ) {
        std::fs::create_dir_all(config_folder.join("profiles")).unwrap();
        if let Some(shared) = shared {
            std::fs::write(config_folder.join("config.toml"), shared).unwrap();
        }
        std::fs::write(
            config_folder.join("profiles").join(format!("{name}.toml")),
            profile,
        )
        .unwrap();
    }

    fn profile_text(root: &Path, setting: Option<(&str, &str)>) -> String {
        let mut text = format!("decks_root = {:?}\n", root);
        if let Some((key, value)) = setting {
            text.push_str(&format!("{key} = {value}\n"));
        }
        text
    }

    fn shared_config_rows() -> Vec<(&'static str, &'static str, &'static str)> {
        vec![
            ("keys.review.failed", "[\"ctrl-z\"]", "[\"ctrl-y\"]"),
            ("keys.review.partly", "[\"ctrl-z\"]", "[\"ctrl-y\"]"),
            ("keys.review.passed", "[\"ctrl-z\"]", "[\"ctrl-y\"]"),
            ("keys.review.up", "[\"ctrl-z\"]", "[\"ctrl-y\"]"),
            ("keys.review.down", "[\"ctrl-z\"]", "[\"ctrl-y\"]"),
            ("keys.review.reveal", "[\"ctrl-z\"]", "[\"ctrl-y\"]"),
            ("keys.review.submit", "[\"ctrl-z\"]", "[\"ctrl-y\"]"),
            ("keys.review.skip", "[\"ctrl-z\"]", "[\"ctrl-y\"]"),
            ("keys.review.remove", "[\"ctrl-z\"]", "[\"ctrl-y\"]"),
            ("keys.review.continue", "[\"ctrl-z\"]", "[\"ctrl-y\"]"),
            ("keys.review.restart", "[\"ctrl-z\"]", "[\"ctrl-y\"]"),
            ("keys.review.ask", "[\"ctrl-z\"]", "[\"ctrl-y\"]"),
            ("keys.review.context", "[\"ctrl-z\"]", "[\"ctrl-y\"]"),
            ("keys.review.hint", "[\"ctrl-z\"]", "[\"ctrl-y\"]"),
            ("keys.review.make_note", "[\"ctrl-z\"]", "[\"ctrl-y\"]"),
            ("keys.review.make_card", "[\"ctrl-z\"]", "[\"ctrl-y\"]"),
            ("keys.review.quit", "[\"ctrl-z\"]", "[\"ctrl-y\"]"),
            ("keys.picker.up", "[\"u\"]", "[\"k\"]"),
            ("keys.picker.down", "[\"d\"]", "[\"j\"]"),
            ("keys.picker.open", "[\"o\"]", "[\"l\"]"),
            ("keys.picker.back", "[\"b\"]", "[\"h\"]"),
            ("keys.picker.filter", "[\"f\"]", "[\"/\"]"),
            ("keys.picker.depth", "[\"d\"]", "[\"v\"]"),
            ("keys.picker.recognize", "[\"r\"]", "[\"1\"]"),
            ("keys.picker.recall", "[\"a\"]", "[\"2\"]"),
            ("keys.picker.reconstruct", "[\"e\"]", "[\"3\"]"),
            ("keys.picker.cram", "[\"m\"]", "[\"c\"]"),
            ("keys.picker.confidence", "[\"n\"]", "[\"f\"]"),
            ("keys.picker.skip_introduction", "[\"i\"]", "[\"s\"]"),
            ("keys.browse.next", "[\"n\"]", "[\"l\"]"),
            ("keys.browse.prev", "[\"p\"]", "[\"h\"]"),
            ("keys.browse.quit", "[\"q\"]", "[\"esc\"]"),
            ("ask.backend", "\"claude\"", "\"codex\""),
            ("ask.command", "\"first\"", "\"second\""),
            ("ask.model", "\"one\"", "\"two\""),
            ("ask.effort", "\"low\"", "\"high\""),
            ("ask.timeout_secs", "10", "20"),
            ("ask.permission_mode", "\"default\"", "\"dontAsk\""),
            ("ask.allowed_tools", "[\"Read\"]", "[\"WebFetch\"]"),
            ("ask.source_access", "false", "true"),
            ("ask.preflight_threshold", "10", "20"),
            ("generate.model", "\"one\"", "\"two\""),
            ("generate.timeout_secs", "10", "20"),
            ("generate.idle_timeout_secs", "30", "40"),
            ("generate.max_cards", "5", "6"),
            ("generate.language", "\"en\"", "\"de\""),
            ("generate.audience", "\"one\"", "\"two\""),
            ("generate.card_style", "\"plain\"", "\"cloze\""),
            ("generate.extra", "\"one\"", "\"two\""),
            ("generate.prompt", "\"one\"", "\"two\""),
            ("generate.review", "false", "true"),
            ("exam.model", "\"one\"", "\"two\""),
            ("exam.effort", "\"low\"", "\"high\""),
            ("exam.timeout_secs", "10", "20"),
            ("exam.pass_threshold", "0.8", "0.9"),
            ("exam.strictness", "\"strict\"", "\"lenient\""),
            ("exam.extra", "\"one\"", "\"two\""),
            ("trace.model", "\"one\"", "\"two\""),
            ("trace.effort", "\"low\"", "\"high\""),
            ("trace.timeout_secs", "10", "20"),
            ("trace.extra", "\"one\"", "\"two\""),
            ("ai.model", "\"one\"", "\"two\""),
            ("ai.distractor_count", "2", "3"),
            ("ai.variant_count", "3", "4"),
            ("ai.keypoint_count", "4", "5"),
            ("ai.timeout_secs", "10", "20"),
            ("log.max_bytes", "1024", "2048"),
            ("log.verbose", "false", "true"),
            ("review.retention", "0.8", "0.9"),
            ("review.recognize_retention", "0.81", "0.91"),
            ("review.retire_after", "\"1w\"", "\"2w\""),
            ("review.introduction_cooldown", "\"1m\"", "\"2m\""),
            ("review.short_term", "false", "true"),
            ("review.max_session", "5", "6"),
            ("review.new_cards_percent", "20", "30"),
        ]
    }

    #[test]
    fn a_shared_file_with_a_decks_root_or_a_serve_section_is_an_unknown_key() {
        for text in ["decks_root = \"/decks\"\n", "[serve]\nport = 7780\n"] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("decks");
            write_profile_fixture(dir.path(), Some(text), "main", &profile_text(&root, None));
            let error = Config::load_profile_in(dir.path(), "main").unwrap_err();
            assert!(format!("{error:#}").contains("unknown field"), "{error:#}");
        }
    }

    #[test]
    fn a_profile_file_without_a_decks_root_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        write_profile_fixture(dir.path(), None, "main", "[log]\nverbose = true\n");
        let error = Config::load_profile_in(dir.path(), "main").unwrap_err();
        assert!(
            format!("{error:#}").contains("has no `decks_root`"),
            "{error:#}"
        );
    }

    #[test]
    fn a_profile_file_with_the_key_decks_dir_is_an_unknown_key() {
        let dir = tempfile::tempdir().unwrap();
        write_profile_fixture(dir.path(), None, "main", "decks_dir = \"/decks\"\n");
        let error = Config::load_profile_in(dir.path(), "main").unwrap_err();
        assert!(format!("{error:#}").contains("unknown field"), "{error:#}");
    }

    #[test]
    fn the_init_template_loads_as_a_shared_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("decks");
        write_profile_fixture(
            dir.path(),
            Some(default_config_toml()),
            "main",
            &profile_text(&root, None),
        );
        Config::load_profile_in(dir.path(), "main").unwrap();
    }

    #[test]
    fn law_every_shared_key_layers_under_the_profile() {
        let rows = shared_config_rows();
        for (key, shared_value, profile_value) in &rows {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("decks");
            let shared = format!("{key} = {shared_value}\n");
            write_profile_fixture(
                dir.path(),
                Some(&shared),
                "main",
                &profile_text(&root, None),
            );
            let expected = Config::from_toml(&shared).unwrap();
            assert_eq!(
                expected,
                Config::load_profile_in(dir.path(), "main").unwrap(),
                "shared-only {key}"
            );

            let profile = profile_text(&root, Some((key, profile_value)));
            write_profile_fixture(dir.path(), Some(&shared), "main", &profile);
            let expected = Config::from_toml(&format!("{key} = {profile_value}\n")).unwrap();
            assert_eq!(
                expected,
                Config::load_profile_in(dir.path(), "main").unwrap(),
                "profile override {key}"
            );
        }

        let row_keys = rows
            .iter()
            .map(|(key, _, _)| *key)
            .collect::<std::collections::BTreeSet<_>>();
        let mut template_keys = std::collections::BTreeSet::new();
        let mut section = "";
        for line in default_config_toml().lines() {
            if let Some(name) = line
                .strip_prefix('[')
                .and_then(|line| line.strip_suffix(']'))
            {
                section = name;
            }
            let Some(setting) = line.trim_start().strip_prefix("# ") else {
                continue;
            };
            let Some((key, _)) = setting.split_once('=') else {
                continue;
            };
            let key = key.trim();
            if key.is_empty() || !key.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
                continue;
            }
            let dotted = format!("{section}.{key}");
            template_keys.insert(dotted.clone());
            assert!(
                row_keys.contains(dotted.as_str()),
                "missing row for {dotted}"
            );
        }
        for key in row_keys {
            assert!(
                template_keys.contains(key),
                "init template is missing {key}"
            );
        }
    }

    #[test]
    fn a_profile_with_only_its_root_inherits_everything_else() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("decks");
        let shared = "[ask]\nbackend = \"codex\"\n[review]\nmax_session = 17\n";
        write_profile_fixture(dir.path(), Some(shared), "main", &profile_text(&root, None));
        let expected = Config::from_toml(shared).unwrap();
        assert_eq!(
            expected,
            Config::load_profile_in(dir.path(), "main").unwrap()
        );
    }

    #[test]
    fn a_bad_value_names_the_file_that_holds_it() {
        for bad_file in ["shared", "profile"] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("decks");
            let bad = "[log]\nmax_bytes = 0\n";
            let shared = (bad_file == "shared").then_some(bad);
            let profile = if bad_file == "profile" {
                profile_text(&root, Some(("log.max_bytes", "0")))
            } else {
                profile_text(&root, None)
            };
            write_profile_fixture(dir.path(), shared, "main", &profile);
            let error = Config::load_profile_in(dir.path(), "main").unwrap_err();
            let expected_path = if bad_file == "shared" {
                shared_file_in(dir.path())
            } else {
                profile_file_in(dir.path(), "main")
            };
            assert!(
                format!("{error:#}").contains(&expected_path.display().to_string()),
                "{error:#}"
            );
        }
    }

    #[test]
    fn a_key_clash_across_both_files_names_both() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("decks");
        write_profile_fixture(
            dir.path(),
            Some("[keys.review]\nfailed = [\"z\"]\n"),
            "main",
            &profile_text(&root, Some(("keys.review.passed", "[\"z\"]"))),
        );
        let error = Config::load_profile_in(dir.path(), "main").unwrap_err();
        let message = format!("{error:#}");
        assert!(
            message.contains(&shared_file_in(dir.path()).display().to_string()),
            "{message}"
        );
        assert!(
            message.contains(&profile_file_in(dir.path(), "main").display().to_string()),
            "{message}"
        );
    }

    #[test]
    fn a_relative_decks_root_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        write_profile_fixture(dir.path(), None, "main", "decks_root = \"decks\"\n");
        let error = Config::load_profile_in(dir.path(), "main").unwrap_err();
        assert!(
            format!("{error:#}").contains("`decks_root` must be an absolute path"),
            "{error:#}"
        );
    }

    #[test]
    fn extra_separators_after_tilde_stay_under_home() {
        assert_eq!(
            PathBuf::from("/home/a/x"),
            expand_decks_root_tilde(Path::new("~//x"), Some(Path::new("/home/a"))).unwrap()
        );
    }

    #[test]
    fn a_path_selects_its_owning_profile_and_rejects_another_flag() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first");
        let second = dir.path().join("second");
        std::fs::create_dir_all(first.join("nested")).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        write_profile_fixture(dir.path(), None, "first", &profile_text(&first, None));
        write_profile_fixture(dir.path(), None, "second", &profile_text(&second, None));

        let selected =
            select_profile_in(dir.path(), None, Some(&first.join("nested/deck.md"))).unwrap();
        assert_eq!("first", selected.name);
        assert_eq!(first, selected.decks_root);
        let error = select_profile_in(
            dir.path(),
            Some("second"),
            Some(&selected.decks_root.join("nested/deck.md")),
        )
        .unwrap_err();
        assert!(
            format!("{error:#}").contains("belongs to profile `first`"),
            "{error:#}"
        );
    }

    #[test]
    fn path_selection_reads_each_config_file_once() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first");
        let second = dir.path().join("second");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        write_profile_fixture(
            dir.path(),
            Some("[review]\nmax_session = 17\n"),
            "first",
            &profile_text(&first, None),
        );
        write_profile_fixture(dir.path(), None, "second", &profile_text(&second, None));

        let target = first.join("deck.md");
        take_config_read_counts();
        take_path_resolution_counts();
        let selection = select_profile_in(dir.path(), None, Some(&target)).unwrap();
        assert_eq!("first", selection.name);
        assert_eq!(
            std::collections::BTreeMap::from([
                (shared_file_in(dir.path()), 1),
                (profile_file_in(dir.path(), "first"), 1),
                (profile_file_in(dir.path(), "second"), 1),
            ]),
            take_config_read_counts()
        );
        assert_eq!(
            Some(&1),
            take_path_resolution_counts().get(&target),
            "the target path must be resolved once, regardless of profile count"
        );
    }

    #[test]
    fn doctor_and_two_path_commands_read_each_config_file_once() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first");
        let second = dir.path().join("second");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        write_profile_fixture(
            dir.path(),
            Some("[review]\nmax_session = 17\n"),
            "first",
            &profile_text(&first, None),
        );
        write_profile_fixture(dir.path(), None, "second", &profile_text(&second, None));
        let expected = std::collections::BTreeMap::from([
            (shared_file_in(dir.path()), 1),
            (profile_file_in(dir.path(), "first"), 1),
            (profile_file_in(dir.path(), "second"), 1),
        ]);

        let first_path = first.join("deck.md");
        take_config_read_counts();
        assert_eq!(
            "first",
            select_profile_for_doctor_file_in(dir.path(), None, &first_path)
                .unwrap()
                .unwrap()
                .name
        );
        assert_eq!(expected, take_config_read_counts(), "doctor selection");

        let second_path = second.join("workspace");
        take_config_read_counts();
        let selected =
            select_profiles_for_paths_in(dir.path(), &[&first_path, &second_path]).unwrap();
        assert_eq!(
            ["first", "second"],
            [selected[0].name.as_str(), selected[1].name.as_str()]
        );
        assert_eq!(expected, take_config_read_counts(), "two-path selection");
    }

    #[test]
    fn the_profile_folder_check_reports_a_file_named_after_a_reserved_name() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        write_profile_fixture(dir.path(), None, "list", &profile_text(&root, None));

        let (folders, errors) = profile_folders_for_diagnosis_in(dir.path()).unwrap();

        assert!(folders.is_empty(), "{folders:?}");
        assert_eq!(
            vec![format!("{:#}", validate_profile_name("list").unwrap_err())],
            errors
        );
    }

    #[test]
    fn the_profile_folder_check_reads_each_config_file_once() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first");
        let second = dir.path().join("second");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        write_profile_fixture(
            dir.path(),
            Some("[review]\nmax_session = 17\n"),
            "first",
            &profile_text(&first, None),
        );
        write_profile_fixture(dir.path(), None, "second", &profile_text(&second, None));
        write_profile_fixture(dir.path(), None, "third", "decks_root = \"decks\"\n");

        take_config_read_counts();
        let (folders, errors) = profile_folders_for_diagnosis_in(dir.path()).unwrap();

        assert_eq!(
            std::collections::BTreeMap::from([
                (shared_file_in(dir.path()), 1),
                (profile_file_in(dir.path(), "first"), 1),
                (profile_file_in(dir.path(), "second"), 1),
                (profile_file_in(dir.path(), "third"), 1),
            ]),
            take_config_read_counts()
        );
        assert_eq!(
            vec!["first", "second"],
            folders
                .iter()
                .map(|folder| folder.name.as_str())
                .collect::<Vec<_>>()
        );
        assert_eq!(1, errors.len(), "{errors:?}");
        assert!(
            errors[0].contains("profile `third`") && errors[0].contains("absolute path"),
            "{errors:?}"
        );

        std::fs::write(shared_file_in(dir.path()), "nonsense = 1\n").unwrap();
        let (folders, errors) = profile_folders_for_diagnosis_in(dir.path()).unwrap();
        assert!(folders.is_empty(), "{folders:?}");
        assert_eq!(
            1,
            errors
                .iter()
                .filter(|error| error.contains("nonsense"))
                .count(),
            "a broken shared file is reported once, not once per profile: {errors:?}"
        );
    }

    #[test]
    fn an_unowned_path_and_a_missing_default_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        let outside = dir.path().join("outside/deck.md");
        std::fs::create_dir_all(&root).unwrap();
        write_profile_fixture(dir.path(), None, "main", &profile_text(&root, None));

        let error = select_profile_in(dir.path(), None, Some(&outside)).unwrap_err();
        assert!(
            format!("{error:#}").contains("is not inside any profile's decks root"),
            "{error:#}"
        );
        let error = select_profile_in(dir.path(), None, None).unwrap_err();
        assert!(
            format!("{error:#}")
                .contains("no default profile; set one with `alix profile default <name>`"),
            "{error:#}"
        );
    }

    #[test]
    fn a_default_marker_must_name_an_existing_profile() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        write_profile_fixture(dir.path(), None, "main", &profile_text(&root, None));
        std::fs::write(dir.path().join("profiles/default"), "missing\n").unwrap();

        let error = select_profile_in(dir.path(), None, None).unwrap_err();
        assert_eq!(
            "no default profile; set one with `alix profile default <name>`",
            error.to_string()
        );
        let error = select_profile_for_diagnosis_in(dir.path(), None).unwrap_err();
        assert_eq!(
            "no default profile; set one with `alix profile default <name>`",
            error.to_string()
        );
    }

    #[test]
    #[cfg_attr(
        windows,
        ignore = "Windows symlink creation requires Developer Mode or elevation"
    )]
    fn ownership_holds_through_symbolic_links_and_missing_descendants() {
        let dir = tempfile::tempdir().unwrap();
        fn link_dir(target: &Path, link: &Path) {
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink(target, link).unwrap();
            }
            #[cfg(windows)]
            {
                std::os::windows::fs::symlink_dir(target, link).unwrap();
            }
        }

        let real_parent = dir.path().join("real-parent");
        let linked_parent = dir.path().join("linked-parent");
        std::fs::create_dir_all(real_parent.join("decks/workspace")).unwrap();
        link_dir(&real_parent, &linked_parent);
        write_profile_fixture(
            dir.path(),
            None,
            "parent",
            &profile_text(&linked_parent.join("decks"), None),
        );

        let root = dir.path().join("root");
        let workspace = root.join("workspace");
        let linked_workspace = dir.path().join("linked-workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        link_dir(&workspace, &linked_workspace);
        write_profile_fixture(dir.path(), None, "workspace", &profile_text(&root, None));

        for (expected, path) in [
            ("parent", linked_parent.join("decks/workspace/new/deck.md")),
            ("parent", real_parent.join("decks/workspace/new/deck.md")),
            ("workspace", workspace.join("new/deck.md")),
            ("workspace", linked_workspace.join("new/deck.md")),
        ] {
            assert_eq!(
                Some(expected.to_string()),
                owning_profile_in(dir.path(), &path).unwrap(),
                "{}",
                path.display()
            );
        }
    }

    #[test]
    fn a_parent_dir_component_does_not_grant_ownership() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first");
        let second = dir.path().join("second");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        write_profile_fixture(dir.path(), None, "first", &profile_text(&first, None));
        write_profile_fixture(dir.path(), None, "second", &profile_text(&second, None));

        assert_eq!(
            Some("second".to_string()),
            owning_profile_in(dir.path(), &first.join("../second/d.md")).unwrap()
        );
        assert_eq!(
            None,
            owning_profile_in(dir.path(), &first.join("../outside/d.md")).unwrap()
        );
    }

    #[test]
    fn an_unresolved_target_path_does_not_call_itself_a_decks_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        let target = root.join("missing/new/../x");

        let error = format!("{:#}", path_is_in_decks_root(&root, &target).unwrap_err());

        assert!(error.contains("cannot resolve path"), "{error}");
        assert!(!error.contains("decks folder"), "{error}");
    }

    #[test]
    fn a_workspace_local_manifest_sets_the_exam_effort_over_the_users() {
        let dir = tempfile::tempdir().unwrap();
        let user = ExamConfig {
            effort: Some("high".to_string()),
            ..ExamConfig::default()
        };
        let rows = [
            ("no local manifest", None, Some("high")),
            (
                "an [exam] effort",
                Some("[exam]\neffort = \"max\"\n"),
                Some("max"),
            ),
            (
                "a blank effort",
                Some("[exam]\neffort = \" \"\n"),
                Some("high"),
            ),
            (
                "an unknown exam key",
                Some("[exam]\nmodel = \"x\"\n"),
                Some("high"),
            ),
        ];
        for (label, local, expected) in rows {
            let path = dir.path().join(LOCAL_MANIFEST);
            match local {
                Some(text) => std::fs::write(&path, text).unwrap(),
                None => {
                    let _ = std::fs::remove_file(&path);
                }
            }
            assert_eq!(
                expected.map(str::to_string),
                user.clone().for_workspace(dir.path()).effort,
                "{label}"
            );
        }
    }

    #[test]
    fn law_profile_names_reject_emptiness_separators_dots_colons_and_reserved_verbs() {
        let invalid = Some("a profile name cannot be empty or contain `/`, `\\`, `.`, or `:`");
        let rows = [
            ("timmy", None),
            ("Default", None),
            ("a-b_c", None),
            ("", invalid),
            ("a/b", invalid),
            ("a\\b", invalid),
            (".", invalid),
            ("..", invalid),
            ("C:", invalid),
            (
                "default",
                Some(
                    "`default` is a reserved profile command; pick another name (reserved: add, list, rename, remove, pair, default)",
                ),
            ),
        ];
        for (name, rejection) in rows {
            let verdict = validate_profile_name(name).map_err(|error| error.to_string());
            assert_eq!(
                rejection.map(str::to_string),
                verdict.err(),
                "profile name {name:?}"
            );
        }
        for verb in RESERVED_PROFILE_NAMES {
            assert!(
                validate_profile_name(verb).is_err(),
                "reserved verb {verb:?} was accepted as a profile name"
            );
        }
    }

    #[test]
    fn review_defaults_when_unset() {
        let config = Config::from_toml("").unwrap();
        assert_eq!(0.9, config.review.retention);
        assert_eq!(Some(365), config.review.retire_after_days);
        assert_eq!(
            crate::scheduler::DEFAULT_INTRODUCTION_COOLDOWN_MS,
            config.review.introduction_cooldown_ms
        );
    }

    #[test]
    fn review_parses_introduction_cooldown_units() {
        let load = |v: &str| {
            Config::from_toml(&format!("[review]\nintroduction_cooldown = \"{v}\"\n"))
                .unwrap()
                .review
                .introduction_cooldown_ms
        };
        assert_eq!(90_000, load("90s"));
        assert_eq!(600_000, load("10m"));
        assert_eq!(3_600_000, load("1h"));
        assert_eq!(120_000, load("2"), "a bare number is minutes");
        assert_eq!(0, load("0"), "zero disables the cooldown");
    }

    #[test]
    fn review_rejects_a_malformed_introduction_cooldown() {
        assert!(Config::from_toml("[review]\nintroduction_cooldown = \"soon\"\n").is_err());
        assert!(Config::from_toml("[review]\nintroduction_cooldown = \"5x\"\n").is_err());
    }

    #[test]
    fn review_parses_retention_and_retire_after() {
        let config =
            Config::from_toml("[review]\nretention = 0.95\nretire_after = \"2w\"\n").unwrap();
        assert_eq!(0.95, config.review.retention);
        assert_eq!(Some(14), config.review.retire_after_days);
    }

    #[test]
    fn review_retire_after_never_disables_retirement() {
        let config = Config::from_toml("[review]\nretire_after = \"never\"\n").unwrap();
        assert_eq!(None, config.review.retire_after_days);
    }

    #[test]
    fn review_retention_is_clamped_to_a_sane_band() {
        let config = Config::from_toml("[review]\nretention = 0.5\n").unwrap();
        assert_eq!(MIN_RETENTION, config.review.retention);
    }

    #[test]
    fn review_short_term_defaults_on_and_parses_off() {
        assert!(Config::from_toml("").unwrap().review.short_term, "default");
        let config = Config::from_toml("[review]\nshort_term = false\n").unwrap();
        assert!(!config.review.short_term, "short_term = false");
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("alix.local.toml"),
            "[review]\nshort_term = false\n",
        )
        .unwrap();
        let resolved = ReviewConfig::default().for_workspace(dir.path());
        assert!(!resolved.short_term, "workspace overlay");
    }

    #[test]
    fn review_rejects_a_malformed_retire_after() {
        assert!(Config::from_toml("[review]\nretire_after = \"soon\"\n").is_err());
    }

    #[test]
    fn every_backend_kind_is_listed_in_all_once() {
        for kind in BackendKind::ALL {
            let at = match kind {
                BackendKind::Claude => 0,
                BackendKind::Gemini => 1,
                BackendKind::Codex => 2,
                BackendKind::Copilot => 3,
            };
            assert_eq!(kind, BackendKind::ALL[at], "{kind:?} sits at its own slot");
        }
    }

    #[test]
    fn for_workspace_overlays_local_overrides() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("alix.local.toml"),
            "[review]\nretention = 0.85\nretire_after = \"never\"\n",
        )
        .unwrap();
        let resolved = ReviewConfig::default().for_workspace(dir.path());
        assert_eq!(0.85, resolved.retention);
        assert_eq!(None, resolved.retire_after_days);
    }

    #[test]
    fn for_workspace_overlays_the_introduction_cooldown() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("alix.local.toml"),
            "[review]\nintroduction_cooldown = \"90s\"\n",
        )
        .unwrap();
        let resolved = ReviewConfig::default().for_workspace(dir.path());
        assert_eq!(90_000, resolved.introduction_cooldown_ms);
        assert_eq!(0.9, resolved.retention);
    }

    #[test]
    fn for_workspace_keeps_base_for_unset_keys() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("alix.local.toml"),
            "[review]\nretention = 0.85\n",
        )
        .unwrap();
        let base = ReviewConfig {
            retention: 0.9,
            retire_after_days: Some(30),
            ..Default::default()
        };
        let resolved = base.for_workspace(dir.path());
        assert_eq!(0.85, resolved.retention);
        assert_eq!(Some(30), resolved.retire_after_days);
    }

    #[test]
    fn review_pacing_keys_parse_and_default_to_unset() {
        let config =
            Config::from_toml("[review]\nmax_session = 5\nnew_cards_percent = 40\n").unwrap();
        assert_eq!(Some(5), config.review.max_session);
        assert_eq!(Some(40), config.review.new_cards_percent);
        let bare = Config::from_toml("").unwrap();
        assert_eq!(None, bare.review.max_session);
        assert_eq!(None, bare.review.new_cards_percent);
    }

    #[test]
    fn new_cards_percent_clamps_to_a_hundred() {
        let config = Config::from_toml("[review]\nnew_cards_percent = 250\n").unwrap();
        assert_eq!(Some(100), config.review.new_cards_percent);
    }

    #[test]
    fn an_unknown_config_key_errors_and_the_message_lists_valid_keys() {
        let err = Config::from_toml("[review]\nmax_new = 5\n").unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.contains("max_session"),
            "serde lists the valid keys: {msg}"
        );
        let err = Config::from_toml("[review]\nlimit = 40\n").unwrap_err();
        assert!(format!("{err:#}").contains("max_session"));
    }

    #[test]
    fn a_review_depth_key_is_rejected() {
        assert!(Config::from_toml("[review]\ndepth = 2\n").is_err());
    }

    #[test]
    fn for_workspace_ignores_a_missing_or_malformed_file() {
        let dir = tempfile::tempdir().unwrap();
        let base = ReviewConfig::default();
        assert_eq!(base, base.for_workspace(dir.path())); // missing → unchanged
        std::fs::write(dir.path().join("alix.local.toml"), "this is = = not toml\n").unwrap();
        assert_eq!(base, base.for_workspace(dir.path())); // malformed → unchanged
    }

    #[test]
    fn review_deadline_defaults_to_none_and_ramp_to_14() {
        let review = ReviewConfig::default();
        assert_eq!(None, review.deadline);
        assert_eq!(14, review.deadline_ramp_days);
    }

    #[test]
    fn for_workspace_overlays_deadline_and_ramp() {
        let dir = tempfile::tempdir().unwrap();
        // The deadline overlay only fires inside a real workspace (manifest + a deck).
        std::fs::write(dir.path().join("alix.toml"), "title = \"W\"\n").unwrap();
        std::fs::create_dir(dir.path().join("decks")).unwrap();
        std::fs::write(
            dir.path().join("decks/a.md"),
            "---\nformat-version: 1\nid: \"deck-a\"\n---\n## q\na\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("alix.local.toml"),
            "[review]\ndeadline = \"2026-09-01\"\ndeadline_ramp = \"3w\"\n",
        )
        .unwrap();
        let resolved = ReviewConfig::default().for_workspace(dir.path());
        assert_eq!(
            Some(chrono::NaiveDate::from_ymd_opt(2026, 9, 1).unwrap()),
            resolved.deadline
        );
        assert_eq!(21, resolved.deadline_ramp_days);
    }

    #[test]
    fn for_workspace_ignores_a_malformed_deadline_but_keeps_other_keys() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("alix.toml"), "title = \"W\"\n").unwrap();
        std::fs::create_dir(dir.path().join("decks")).unwrap();
        std::fs::write(
            dir.path().join("decks/a.md"),
            "---\nformat-version: 1\nid: \"deck-a\"\n---\n## q\na\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("alix.local.toml"),
            "[review]\ndeadline = \"soonish\"\nretention = 0.85\n",
        )
        .unwrap();
        let resolved = ReviewConfig::default().for_workspace(dir.path());
        assert_eq!(None, resolved.deadline);
        assert_eq!(0.85, resolved.retention);
    }

    #[test]
    fn a_plain_folder_gets_no_deadline_overlay() {
        let dir = tempfile::tempdir().unwrap();
        // Deliberately no alix.toml manifest: a bare tempdir is not a workspace.
        std::fs::write(
            dir.path().join("alix.local.toml"),
            "[review]\ndeadline = \"2026-09-01\"\nretention = 0.85\n",
        )
        .unwrap();
        let resolved = ReviewConfig::default().for_workspace(dir.path());
        assert_eq!(None, resolved.deadline, "a plain folder's deadline is dead");
        assert_eq!(0.85, resolved.retention, "pacing keys stay folder-friendly");
    }

    #[test]
    fn ramp_days_parse_units_and_zero() {
        assert_eq!(14, parse_ramp_days("14d").unwrap());
        assert_eq!(21, parse_ramp_days("3w").unwrap());
        assert_eq!(10, parse_ramp_days("10").unwrap(), "bare number is days");
        assert_eq!(0, parse_ramp_days("0").unwrap(), "0 = cap only, no ramp");
        assert!(parse_ramp_days("soon").is_err());
        assert!(parse_ramp_days("5m").is_err(), "months are not a ramp unit");
    }

    #[test]
    fn the_global_config_rejects_deadline_keys() {
        // A deadline is a per-workspace concept; the global [review] table
        // must refuse it loudly (serde deny_unknown_fields).
        assert!(Config::from_toml("[review]\ndeadline = \"2026-09-01\"\n").is_err());
        assert!(Config::from_toml("[review]\ndeadline_ramp = \"14d\"\n").is_err());
    }

    #[test]
    fn parse_retire_after_units() {
        assert!(parse_retire_after("0d").is_err());
        assert_eq!(Some(365), parse_retire_after("1y").unwrap());
        assert_eq!(Some(180), parse_retire_after("6m").unwrap());
        assert_eq!(Some(14), parse_retire_after("2w").unwrap());
        assert_eq!(Some(30), parse_retire_after("30d").unwrap());
        assert_eq!(Some(45), parse_retire_after("45").unwrap());
        assert_eq!(None, parse_retire_after("never").unwrap());
        assert!(parse_retire_after("").is_err());
        assert!(parse_retire_after("1x").is_err());
    }

    #[test]
    fn parse_single_chars() {
        assert_eq!(
            KeyPattern {
                key: Key::Char('j'),
                ctrl: false
            },
            parse_key("j").unwrap()
        );
        assert_eq!(
            KeyPattern {
                key: Key::Char('1'),
                ctrl: false
            },
            parse_key("1").unwrap()
        );
    }

    #[test]
    fn parse_special_keys() {
        assert_eq!(Key::Char(' '), parse_key("space").unwrap().key);
        assert_eq!(Key::Enter, parse_key("enter").unwrap().key);
        assert_eq!(Key::Enter, parse_key("return").unwrap().key);
        assert_eq!(Key::Tab, parse_key("tab").unwrap().key);
        assert_eq!(Key::Esc, parse_key("ESC").unwrap().key);
        assert_eq!(Key::Backspace, parse_key("backspace").unwrap().key);
    }

    #[test]
    fn parse_ctrl_combinations() {
        assert_eq!(
            KeyPattern {
                key: Key::Char('s'),
                ctrl: true
            },
            parse_key("ctrl-s").unwrap()
        );
        assert_eq!(
            KeyPattern {
                key: Key::Backspace,
                ctrl: true
            },
            parse_key("ctrl-backspace").unwrap()
        );
    }

    #[test]
    fn plain_char_requires_a_character_without_control() {
        assert!(parse_key("j").unwrap().is_plain_char());
        assert!(!parse_key("ctrl-j").unwrap().is_plain_char());
        assert!(!parse_key("enter").unwrap().is_plain_char());
        assert!(!parse_key("ctrl-enter").unwrap().is_plain_char());
    }

    #[test]
    fn parse_rejects_garbage() {
        assert!(parse_key("jj").is_err());
        assert!(parse_key("").is_err());
        assert!(parse_key("ctrl-").is_err());
        assert!(parse_key("super-x").is_err());
    }

    #[test]
    fn display_labels() {
        assert_eq!("j", parse_key("j").unwrap().to_string());
        assert_eq!("SPACE", parse_key("space").unwrap().to_string());
        assert_eq!("Ctrl-S", parse_key("ctrl-s").unwrap().to_string().as_str());
        assert_eq!("ESC", parse_key("esc").unwrap().to_string());
    }

    #[test]
    fn binding_label_uses_the_first_key_or_nothing_for_an_unbound_action() {
        assert_eq!("j", Bindings::label(&[parse_key("j").unwrap()]));
        assert_eq!("", Bindings::label(&[]));
    }

    #[test]
    fn defaults_are_consistent_and_an_empty_shared_file_parses() {
        assert_eq!(Bindings::default(), Config::default().keys);
        assert!(Config::from_toml("").is_ok());
    }

    #[test]
    fn rebind_grades_to_jkl() {
        let config = Config::from_toml(
            "[keys.review]\nfailed = [\"j\"]\npartly = [\"k\"]\npassed = [\"l\"]\n",
        )
        .unwrap();
        assert_eq!(vec![parse_key("j").unwrap()], config.keys.failed);
        assert_eq!(vec![parse_key("k").unwrap()], config.keys.partly);
        assert_eq!(vec![parse_key("l").unwrap()], config.keys.passed);
        assert_eq!(Bindings::default().quit, config.keys.quit);
    }

    #[test]
    fn skip_and_remove_have_no_default_key_and_ask_defaults_to_a() {
        let review = Bindings::default();
        assert!(review.skip.is_empty(), "review.skip: {:?}", review.skip);
        assert!(
            review.remove.is_empty(),
            "review.remove: {:?}",
            review.remove
        );
        assert_eq!(vec![parse_key("a").unwrap()], review.ask, "review.ask");
    }

    #[test]
    fn the_default_bindings_pass_every_load_time_key_check() {
        let review = Bindings::default();
        check_submit(&review.submit).unwrap();
        check_collisions("review", REVIEW_PHASES, &review.actions()).unwrap();
        let browse = BrowseBindings::default();
        check_collisions("browse", BROWSE_PHASES, &browse.actions()).unwrap();
    }

    #[test]
    fn a_submit_key_is_rejected_exactly_when_it_is_a_plain_character() {
        for key in [
            "x",
            "1",
            "?",
            "space",
            "enter",
            "tab",
            "backspace",
            "ctrl-x",
            "ctrl-enter",
        ] {
            let pattern = parse_key(key).unwrap();
            let toml = format!("[keys.review]\nsubmit = [\"ctrl-m\", \"{key}\"]\n");
            let result = Config::from_toml(&toml);
            if pattern.is_plain_char() {
                let msg = format!("{:#}", result.expect_err(key));
                assert!(
                    msg.contains("review.submit") && msg.contains(&pattern.to_string()),
                    "submit {key}: the error names the action and the key: {msg}"
                );
                assert!(
                    msg.contains("as text"),
                    "submit {key}: the error says why: {msg}"
                );
            } else {
                assert!(result.is_ok(), "submit {key}: {:?}", result.err());
            }
        }
    }

    fn key_sets() -> [(&'static str, Phases, Vec<&'static str>); 2] {
        [
            (
                "review",
                REVIEW_PHASES,
                Bindings::default().actions().map(|(name, _)| name).to_vec(),
            ),
            (
                "browse",
                BROWSE_PHASES,
                BrowseBindings::default()
                    .actions()
                    .map(|(name, _)| name)
                    .to_vec(),
            ),
        ]
    }

    fn shares_a_phase(phases: Phases, a: &str, b: &str) -> bool {
        phases
            .iter()
            .any(|(_, live)| live.contains(&a) && live.contains(&b))
    }

    #[test]
    fn two_actions_may_share_a_key_only_when_no_phase_has_both_live() {
        let sets = key_sets();
        for (set, phases, names) in sets {
            for (i, a) in names.iter().enumerate() {
                for b in &names[i + 1..] {
                    let toml = format!("[keys.{set}]\n{a} = [\"ctrl-z\"]\n{b} = [\"ctrl-z\"]\n");
                    let result = Config::from_toml(&toml);
                    if shares_a_phase(phases, a, b) {
                        let msg = format!("{:#}", result.expect_err(&toml));
                        assert!(
                            msg.contains("Ctrl-Z")
                                && msg.contains(&format!("{set}.{a}"))
                                && msg.contains(&format!("{set}.{b}")),
                            "{set}.{a} + {set}.{b}: the error names the key and both actions: {msg}"
                        );
                    } else {
                        assert!(result.is_ok(), "{set}.{a} + {set}.{b}: {:?}", result.err());
                    }
                }
            }
        }
    }

    #[test]
    fn the_keys_reveal_shares_with_continue_and_submit_stay_legal_across_phases() {
        for (a, b) in [
            ("reveal", "continue"),
            ("reveal", "submit"),
            ("submit", "continue"),
        ] {
            assert!(
                !shares_a_phase(REVIEW_PHASES, a, b),
                "{a} + {b} share a phase"
            );
        }
        let defaults = Bindings::default();
        let enter = parse_key("enter").unwrap();
        for list in [&defaults.reveal, &defaults.cont, &defaults.submit] {
            assert!(
                list.contains(&enter),
                "enter stays a shared default: {list:?}"
            );
        }
    }

    #[test]
    fn trace_reveal_does_not_make_reveal_and_failed_a_collision() {
        let result =
            Config::from_toml("[keys.review]\nreveal = [\"ctrl-z\"]\nfailed = [\"ctrl-z\"]\n");
        assert!(
            result.is_ok(),
            "trace reveal has no reveal action: {:?}",
            result.err()
        );
    }

    #[test]
    fn every_phase_names_only_real_actions_and_every_action_is_live_somewhere() {
        let sets = key_sets();
        for (set, phases, names) in sets {
            for (phase, live) in phases {
                for action in *live {
                    assert!(names.contains(action), "{set} phase {phase} names {action}");
                }
            }
            for action in &names {
                assert!(
                    phases.iter().any(|(_, live)| live.contains(action)),
                    "{set}.{action} is live in no phase"
                );
            }
        }
    }

    #[test]
    fn continue_is_a_valid_table_key() {
        let config = Config::from_toml("[keys.review]\ncontinue = [\"ctrl-n\"]\n").unwrap();
        assert_eq!(vec![parse_key("ctrl-n").unwrap()], config.keys.cont);
    }

    #[test]
    fn review_nav_keys_default_to_k_j_and_can_be_rebound() {
        assert_eq!(vec![parse_key("k").unwrap()], Bindings::default().up);
        assert_eq!(vec![parse_key("j").unwrap()], Bindings::default().down);
        let config = Config::from_toml("[keys.review]\nup = [\"w\"]\ndown = [\"s\"]\n").unwrap();
        assert_eq!(vec![parse_key("w").unwrap()], config.keys.up);
        assert_eq!(vec![parse_key("s").unwrap()], config.keys.down);
    }

    #[test]
    fn no_default_binding_claims_a_browser_or_system_shortcut() {
        let reserved: Vec<KeyPattern> = ["ctrl-n", "ctrl-t", "ctrl-w", "ctrl-c", "ctrl-v"]
            .iter()
            .map(|s| parse_key(s).unwrap())
            .collect();
        let Bindings {
            failed,
            partly,
            passed,
            up,
            down,
            reveal,
            submit,
            skip,
            remove,
            cont,
            restart,
            ask,
            context,
            hint,
            make_note,
            make_card,
            quit,
        } = Bindings::default();
        let PickerKeys {
            up: picker_up,
            down: picker_down,
            open,
            back,
            filter,
            depth,
            recognize,
            recall,
            reconstruct,
            cram,
            confidence,
            skip_introduction,
        } = PickerKeys::default();
        let BrowseBindings {
            next,
            prev,
            quit: browse_quit,
        } = BrowseBindings::default();
        let defaults = [
            ("review.failed", failed),
            ("review.partly", partly),
            ("review.passed", passed),
            ("review.up", up),
            ("review.down", down),
            ("review.reveal", reveal),
            ("review.submit", submit),
            ("review.skip", skip),
            ("review.remove", remove),
            ("review.continue", cont),
            ("review.restart", restart),
            ("review.ask", ask),
            ("review.context", context),
            ("review.hint", hint),
            ("review.make_note", make_note),
            ("review.make_card", make_card),
            ("review.quit", quit),
            ("picker.up", picker_up),
            ("picker.down", picker_down),
            ("picker.open", open),
            ("picker.back", back),
            ("picker.filter", filter),
            ("picker.depth", depth),
            ("picker.recognize", recognize),
            ("picker.recall", recall),
            ("picker.reconstruct", reconstruct),
            ("picker.cram", cram),
            ("picker.confidence", confidence),
            ("picker.skip_introduction", skip_introduction),
            ("browse.next", next),
            ("browse.prev", prev),
            ("browse.quit", browse_quit),
        ];
        for (action, keys) in &defaults {
            for key in keys {
                assert!(
                    !reserved.contains(key),
                    "{action} defaults to {key}, which the browser or the system reserves"
                );
            }
        }
    }

    #[test]
    fn tutor_distill_keys_default_and_can_be_rebound() {
        assert_eq!(
            vec![parse_key("ctrl-s").unwrap()],
            Bindings::default().make_note
        );
        assert_eq!(
            vec![parse_key("ctrl-d").unwrap()],
            Bindings::default().make_card
        );
        let config = Config::from_toml(
            "[keys.review]\nmake_note = [\"ctrl-y\"]\nmake_card = [\"ctrl-u\"]\n",
        )
        .unwrap();
        assert_eq!(vec![parse_key("ctrl-y").unwrap()], config.keys.make_note);
        assert_eq!(vec![parse_key("ctrl-u").unwrap()], config.keys.make_card);
    }

    #[test]
    fn picker_keys_override_and_default() {
        let config = Config::from_toml("[keys.picker]\ndown = [\"n\"]\nopen = [\"o\"]\n").unwrap();
        assert_eq!(vec![parse_key("n").unwrap()], config.picker.down);
        assert_eq!(vec![parse_key("o").unwrap()], config.picker.open);
        assert_eq!(PickerKeys::default().up, config.picker.up);
        assert_eq!(PickerKeys::default().depth, config.picker.depth);
    }

    #[test]
    fn depth_menu_keys_override_and_default() {
        let config =
            Config::from_toml("[keys.picker]\ndepth = [\"s\"]\nreconstruct = [\"3\", \"e\"]\n")
                .unwrap();
        assert_eq!(vec![parse_key("s").unwrap()], config.picker.depth);
        assert_eq!(
            vec![parse_key("3").unwrap(), parse_key("e").unwrap()],
            config.picker.reconstruct
        );
        assert_eq!(vec![parse_key("1").unwrap()], config.picker.recognize);
        assert_eq!(vec![parse_key("2").unwrap()], config.picker.recall);
    }

    #[test]
    fn unknown_action_is_rejected() {
        assert!(Config::from_toml("[keys.review]\nfrobnicate = [\"x\"]\n").is_err());
    }

    #[test]
    fn unknown_section_is_rejected() {
        assert!(Config::from_toml("[keyz]\nagain = [\"x\"]\n").is_err());
    }

    #[test]
    fn unnested_key_sections_are_rejected() {
        assert!(Config::from_toml("[picker]\ndown = [\"n\"]\n").is_err());
        assert!(Config::from_toml("[browse]\nnext = [\"n\"]\n").is_err());
    }

    #[test]
    fn bad_key_in_binding_is_rejected() {
        let err = Config::from_toml("[keys.review]\nfailed = [\"jj\"]\n").unwrap_err();
        assert!(format!("{err:#}").contains("failed"));
    }

    #[test]
    fn template_parses_to_defaults() {
        let config = Config::from_toml(default_config_toml()).unwrap();
        assert_eq!(Config::default(), config);
    }

    #[test]
    fn template_commented_values_equal_defaults() {
        let uncommented = default_config_toml()
            .lines()
            .map(|line| match line.trim_start().strip_prefix("# ") {
                Some(rest) if is_setting_line(rest) => rest,
                _ => line,
            })
            .collect::<Vec<_>>()
            .join("\n");
        let config = Config::from_toml(&uncommented).unwrap();
        assert_eq!(Config::default(), config);
    }

    // Excludes max_session/new_cards_percent: their template values are
    // effective defaults, not the struct's actual `None`.
    fn is_setting_line(s: &str) -> bool {
        let Some((key, _)) = s.split_once('=') else {
            return false;
        };
        let key = key.trim();
        !key.is_empty()
            && !matches!(key, "max_session" | "new_cards_percent")
            && key.chars().all(|c| c.is_ascii_lowercase() || c == '_')
    }

    /// Every action the manual names as rebindable must actually
    /// deserialize. The raw key structs deny unknown fields, so a documented
    /// but unwired action does not cost the user one binding: the whole
    /// config fails to parse and every other setting goes with it.
    #[test]
    fn every_action_the_manual_names_is_settable() {
        let named: [(&str, &[&str]); 2] = [
            (
                "review",
                &[
                    "failed",
                    "partly",
                    "passed",
                    "up",
                    "down",
                    "reveal",
                    "submit",
                    "skip",
                    "remove",
                    "continue",
                    "restart",
                    "ask",
                    "context",
                    "make_note",
                    "make_card",
                    "quit",
                ],
            ),
            (
                "picker",
                &[
                    "up",
                    "down",
                    "open",
                    "back",
                    "filter",
                    "depth",
                    "recognize",
                    "recall",
                    "reconstruct",
                    "cram",
                    "confidence",
                    "skip_introduction",
                ],
            ),
        ];
        for (surface, actions) in named {
            for action in actions {
                let toml = format!("[keys.{surface}]\n{action} = [\"ctrl-z\"]\n");
                assert!(
                    Config::from_toml(&toml).is_ok(),
                    "[keys.{surface}] {action} must deserialize"
                );
            }
        }
    }

    #[test]
    fn ask_section_overrides_defaults() {
        let config = Config::from_toml(
            "[ask]\ncommand = \"my-claude\"\nmodel = \"haiku\"\ntimeout_secs = 30\n",
        )
        .unwrap();
        assert_eq!("my-claude", config.ask.command);
        assert_eq!(Some("haiku".to_string()), config.ask.model);
        assert_eq!(30, config.ask.timeout_secs);
        assert_eq!("dontAsk", config.ask.permission_mode);
        assert_eq!(vec!["WebFetch", "WebSearch"], config.ask.allowed_tools);
    }

    #[test]
    fn trace_defaults_to_high_effort_and_backend_chosen_model() {
        let trace = Config::default().trace;
        assert_eq!(None, trace.model);
        assert_eq!(Some("high".to_string()), trace.effort);
    }

    #[test]
    fn trace_section_overrides_model_and_effort() {
        let config = Config::from_toml("[trace]\nmodel = \"sonnet\"\neffort = \"max\"\n").unwrap();
        assert_eq!(Some("sonnet".to_string()), config.trace.model);
        assert_eq!(Some("max".to_string()), config.trace.effort);
    }

    #[test]
    fn ask_effort_is_off_by_default_and_overridable() {
        assert_eq!(None, Config::default().ask.effort);
        let config = Config::from_toml("[ask]\neffort = \"medium\"\n").unwrap();
        assert_eq!(Some("medium".to_string()), config.ask.effort);
    }

    #[test]
    fn ai_defaults_to_three_distractors_and_cli_model() {
        let ai = Config::default().ai;
        assert_eq!(3, ai.distractor_count);
        assert_eq!(None, ai.model);
    }

    #[test]
    fn ai_section_overrides_defaults() {
        let config = Config::from_toml("[ai]\ndistractor_count = 5\nmodel = \"haiku\"\n").unwrap();
        assert_eq!(5, config.ai.distractor_count);
        assert_eq!(Some("haiku".to_string()), config.ai.model);
    }

    #[test]
    fn ai_empty_model_means_cli_default() {
        let config = Config::from_toml("[ai]\nmodel = \"\"\n").unwrap();
        assert_eq!(None, config.ai.model);
    }

    #[test]
    fn unknown_ai_setting_is_rejected() {
        assert!(Config::from_toml("[ai]\nbogus = 1\n").is_err());
    }

    #[test]
    fn serve_audience_defaults_to_adult_and_parses_kids() {
        let def = Config::default();
        assert_eq!(def.serve.audience, Audience::Adult);
        let c = Config::from_toml("[serve]\naudience = \"kids\"\n").unwrap();
        assert_eq!(c.serve.audience, Audience::Kids);
    }

    #[test]
    fn log_defaults_are_bounded_and_the_section_is_strictly_configurable() {
        let defaults = Config::default();
        assert_eq!(crate::log::DEFAULT_MAX_BYTES, defaults.log.max_bytes);
        assert!(!defaults.log.verbose);

        let configured = Config::from_toml("[log]\nmax_bytes = 4096\nverbose = true\n").unwrap();
        assert_eq!(4096, configured.log.max_bytes);
        assert!(configured.log.verbose);
        assert!(Config::from_toml("[log]\nmax_bytes = 0\n").is_err());
        assert!(Config::from_toml("[log]\nlevel = \"debug\"\n").is_err());
        assert!(default_config_toml().contains("[log]"));
    }

    #[test]
    fn ask_permission_and_tools_are_configurable() {
        let config = Config::from_toml(
            "[ask]\npermission_mode = \"bypassPermissions\"\n\
             allowed_tools = [\"WebFetch\", \"Read\"]\n",
        )
        .unwrap();
        assert_eq!("bypassPermissions", config.ask.permission_mode);
        assert_eq!(vec!["WebFetch", "Read"], config.ask.allowed_tools);
    }

    #[test]
    fn empty_model_means_cli_default() {
        let config = Config::from_toml("[ask]\nmodel = \"\"\n").unwrap();
        assert_eq!(None, config.ask.model);
    }

    #[test]
    fn unknown_ask_setting_is_rejected() {
        assert!(Config::from_toml("[ask]\ntemperature = 1.0\n").is_err());
    }

    #[test]
    fn exam_strictness_defaults_to_balanced_and_parses() {
        assert_eq!(Strictness::Balanced, Config::default().exam.strictness);
        let config = Config::from_toml("[exam]\nstrictness = \"strict\"\n").unwrap();
        assert_eq!(Strictness::Strict, config.exam.strictness);
        let config = Config::from_toml("[exam]\nstrictness = \"LENIENT\"\n").unwrap();
        assert_eq!(Strictness::Lenient, config.exam.strictness);
    }

    #[test]
    fn an_undefined_exam_config_key_holding_a_positive_integer_fails_to_load() {
        let err = Config::from_toml("[exam]\nnum_questions = 3\n").unwrap_err();
        assert!(format!("{err:#}").contains("num_questions"), "{err:#}");
    }

    #[test]
    fn invalid_exam_strictness_is_rejected() {
        let err = Config::from_toml("[exam]\nstrictness = \"harsh\"\n").unwrap_err();
        assert!(format!("{err:#}").contains("strictness"));
    }

    #[test]
    fn an_undefined_exam_config_key_holding_zero_fails_to_load() {
        let err = Config::from_toml("[exam]\nretry_cooldown_secs = 0\n").unwrap_err();
        let message = format!("{err:#}");
        assert!(message.contains("retry_cooldown_secs"), "{message}");
    }

    #[test]
    fn generation_language_and_card_style_default_and_parse() {
        let defaults = Config::default();
        assert_eq!(None, defaults.generate.language);
        assert_eq!(None, defaults.generate.audience);
        assert_eq!(GenerateCardStyle::Mixed, defaults.generate.card_style);
        assert_eq!(3600, defaults.generate.timeout_secs);
        assert_eq!(300, defaults.generate.idle_timeout_secs);

        let config = Config::from_toml(
            "[generate]\ntimeout_secs = 7200\nidle_timeout_secs = 600\n\
             language = \"German\"\naudience = \"new voters\"\n\
             card_style = \"authored-choices\"\n",
        )
        .unwrap();
        assert_eq!(7200, config.generate.timeout_secs);
        assert_eq!(600, config.generate.idle_timeout_secs);
        assert_eq!(Some("German".to_string()), config.generate.language);
        assert_eq!(Some("new voters".to_string()), config.generate.audience);
        assert_eq!(
            GenerateCardStyle::AuthoredChoices,
            config.generate.card_style
        );

        for style in [
            GenerateCardStyle::Mixed,
            GenerateCardStyle::Plain,
            GenerateCardStyle::Cloze,
            GenerateCardStyle::AuthoredChoices,
        ] {
            assert_eq!(Some(style), GenerateCardStyle::parse(style.as_str()));
        }

        let generated = default_config_toml();
        assert!(generated.contains("# language = \"\""));
        assert!(generated.contains("# audience = \"\""));
        assert!(generated.contains("# card_style = \"mixed\""));
    }

    #[test]
    fn generation_timeout_keeps_long_structured_runs_and_caps_unstructured_runs() {
        let mut config = GenerateDeckConfig::default();
        assert_eq!(3600, config.timeout_for(true));
        assert_eq!(300, config.timeout_for(false));

        config.timeout_secs = 120;
        assert_eq!(120, config.timeout_for(false));

        config.timeout_secs = 3600;
        config.idle_timeout_secs = 0;
        assert_eq!(3600, config.timeout_for(false));
    }

    #[test]
    fn invalid_generation_card_style_is_rejected() {
        let err = Config::from_toml("[generate]\ncard_style = \"quiz-like\"\n").unwrap_err();
        assert!(format!("{err:#}").contains("card_style"));
    }

    #[test]
    fn browse_keys_default_to_vim_and_are_rebindable() {
        let defaults = BrowseBindings::default();
        assert_eq!(parse_key("l").unwrap(), defaults.next[0]);
        assert_eq!(parse_key("h").unwrap(), defaults.prev[0]);

        let config = Config::from_toml("[keys.browse]\nnext = [\"j\"]\nprev = [\"k\"]\n").unwrap();
        assert_eq!(vec![parse_key("j").unwrap()], config.browse.next);
        assert_eq!(vec![parse_key("k").unwrap()], config.browse.prev);
        assert_eq!(defaults.quit, config.browse.quit);
    }

    #[test]
    fn unknown_browse_setting_is_rejected() {
        assert!(Config::from_toml("[keys.browse]\nfirst = [\"g\"]\n").is_err());
    }

    #[test]
    fn backend_defaults_to_claude() {
        assert_eq!(BackendKind::Claude, Config::default().ask.backend);
        let config = Config::from_toml("").unwrap();
        assert_eq!(BackendKind::Claude, config.ask.backend);
    }

    #[test]
    fn backend_gemini_parses() {
        let config = Config::from_toml("[ask]\nbackend = \"gemini\"\n").unwrap();
        assert_eq!(BackendKind::Gemini, config.ask.backend);
        assert_eq!("claude", config.ask.command);
    }

    #[test]
    fn backend_names_round_trip_through_the_config_parser() {
        for kind in [
            BackendKind::Claude,
            BackendKind::Gemini,
            BackendKind::Codex,
            BackendKind::Copilot,
        ] {
            let toml = format!("[ask]\nbackend = \"{}\"\n", kind.name());
            let config = Config::from_toml(&toml).unwrap();
            assert_eq!(
                kind, config.ask.backend,
                "name() must be the parser's inverse"
            );
        }
    }

    #[test]
    fn backend_parsing_is_case_insensitive() {
        let config = Config::from_toml("[ask]\nbackend = \"Claude\"\n").unwrap();
        assert_eq!(BackendKind::Claude, config.ask.backend);
        let config = Config::from_toml("[ask]\nbackend = \"CODEX\"\n").unwrap();
        assert_eq!(BackendKind::Codex, config.ask.backend);
        let config = Config::from_toml("[ask]\nbackend = \"Copilot\"\n").unwrap();
        assert_eq!(BackendKind::Copilot, config.ask.backend);
    }

    #[test]
    fn unknown_backend_is_rejected() {
        let err = Config::from_toml("[ask]\nbackend = \"grok\"\n").unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.contains("backend"),
            "error should mention 'backend': {msg}"
        );
    }

    #[test]
    fn local_review_lint_flags_malformed_deadline_keys() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(LOCAL_MANIFEST),
            "[review]\ndeadline = \"soonish\"\ndeadline_ramp = \"5m\"\n",
        )
        .unwrap();
        let complaints = local_review_lint(dir.path());
        assert_eq!(2, complaints.len());
        assert!(complaints[0].contains("deadline"));

        std::fs::write(
            dir.path().join(LOCAL_MANIFEST),
            "[review]\ndeadline = \"2026-09-01\"\n",
        )
        .unwrap();
        assert!(local_review_lint(dir.path()).is_empty());
        let empty = tempfile::tempdir().unwrap();
        assert!(local_review_lint(empty.path()).is_empty());
    }

    #[test]
    fn local_review_lint_surfaces_a_manifest_parse_failure_instead_of_dropping_the_overlay() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(LOCAL_MANIFEST),
            "[review]\nlimit = 40\ndeadline = \"2026-09-01\"\n",
        )
        .unwrap();
        let complaints = local_review_lint(dir.path());
        assert_eq!(
            1,
            complaints.len(),
            "the parse failure is a complaint, not silence"
        );
        assert!(
            complaints[0].contains(LOCAL_MANIFEST),
            "names the file: {}",
            complaints[0]
        );
        assert!(
            complaints[0].contains("max_session"),
            "serde's unknown-field message lists the valid keys: {}",
            complaints[0]
        );
    }

    #[test]
    fn for_workspace_stays_lenient_on_an_unparseable_manifest() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(LOCAL_MANIFEST),
            "[review]\nlimit = 40\nretention = 0.8\n",
        )
        .unwrap();
        // Review time must not blow up on an unparseable manifest; the doctor
        // lint is where the user hears about it.
        let resolved = ReviewConfig::default().for_workspace(dir.path());
        assert_eq!(ReviewConfig::default().retention, resolved.retention);
    }
}

#[cfg(all(test, feature = "full"))]
mod clap_parity {
    use clap::ValueEnum;

    use super::*;

    #[test]
    fn parse_matches_the_clap_value_names() {
        for variant in Strictness::value_variants() {
            let name = variant.to_possible_value().expect("a value name");
            assert_eq!(
                Some(*variant),
                Strictness::parse(name.get_name()),
                "{name:?}"
            );
        }
        assert_eq!(None, Strictness::parse("no-such-value"));
    }
}
