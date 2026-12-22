// Enables `#[coverage(off)]` under nightly coverage builds, used on a
// handful of functions a deterministic test can't meaningfully drive.
#![cfg_attr(coverage_nightly, feature(coverage_attribute))]
// Raised for the contract suite's widest `json!` snapshot (a `DeckListDto`
// nesting many-keyed `DeckItemDto` rows), which exceeds the default limit.
#![recursion_limit = "256"]

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
// Empty when the build had no git checkout to describe.
pub const COMMIT: &str = git_version::git_version!(
    args = ["--always", "--dirty=-dirty", "--abbrev=12"],
    fallback = ""
);

pub fn commit_label() -> &'static str {
    if COMMIT.is_empty() { "unknown" } else { COMMIT }
}

pub fn long_version() -> &'static str {
    static LONG: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    LONG.get_or_init(|| version_with(COMMIT))
}

fn version_with(commit: &str) -> String {
    if commit.is_empty() {
        VERSION.to_string()
    } else {
        format!("{VERSION} ({commit})")
    }
}

pub mod answer;
#[cfg(feature = "full")]
pub mod ask;
pub mod assemble;
pub mod assets;
pub mod augment;
#[cfg(feature = "full")]
pub mod augment_ai;
#[cfg(feature = "full")]
pub mod authoring_guide;
#[cfg(feature = "full")]
pub mod backend;
#[cfg(feature = "full")]
pub mod bug_report;
pub mod cache;
#[cfg(feature = "full")]
pub mod calibrate;
pub mod card;
pub mod choice;
pub mod cite;
pub mod config;
pub mod deck;
#[cfg(feature = "full")]
pub mod deck_transfer;
pub mod dedup;
pub mod depth;
// The fence grammar, fingerprint, and geometry types are lean (the mobile
// core reads frozen diagrams); only the renderer half is full-gated inside.
pub mod diagram;
#[cfg(feature = "full")]
pub mod doctor;
mod entities;
#[cfg(feature = "full")]
pub mod exam;
pub mod exam_carried;
pub mod exam_ideas;
pub mod exam_prompt;
pub mod exam_status;
#[cfg(feature = "full")]
pub mod explore;
mod fsio;
#[cfg(feature = "full")]
pub mod generate;
#[cfg(feature = "full")]
pub mod icon;
#[cfg(feature = "full")]
pub mod import;
pub mod inline;
pub mod invisible;
pub mod library;
pub mod listing;
pub mod locator;
pub mod log;
pub mod math;
pub mod parser;
pub mod personal;
pub mod profile;
pub mod sidecar;
pub use sidecar::{
    DeckCard, FileEntry, Finding, Orphan, Role, SessionCard, SidecarBlock, classify, merge,
};
pub mod paired;
#[cfg(feature = "full")]
pub mod picker;
#[cfg(feature = "full")]
pub mod qr;
#[cfg(feature = "full")]
pub mod recent;
pub mod render;
pub mod review;
pub mod scheduler;
#[cfg(feature = "full")]
pub mod serve;
#[cfg(feature = "full")]
pub mod server_probe;
pub mod session;
#[cfg(feature = "full")]
pub mod share;
pub mod source;
pub mod sources;
pub mod stamp;
pub mod state;
pub mod store;
pub mod sync;
pub mod time;
pub mod title;
pub mod token;
pub mod token_file;
pub mod topic;
pub mod trace;
#[cfg(feature = "full")]
pub mod trace_ai;
pub mod tutorial;
pub mod walk;
pub mod workspace;
#[cfg(feature = "full")]
pub mod workspace_update;

// The fake CLIs are /bin/sh scripts written by the `full`-gated AI modules,
// so the module is unix-only; Windows CI runs the persistence suites without
// it. Its exec lock is taken by every forking test, not only those modules'.
#[cfg(all(test, feature = "full", unix))]
mod testutil;

#[cfg(all(test, feature = "full"))]
mod exam_probes;

#[cfg(all(test, feature = "full"))]
mod tutor_probes;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_long_version_names_the_commit_and_falls_back_to_the_version_alone() {
        assert_eq!(version_with(""), VERSION, "no git: the version alone");
        assert_eq!(
            version_with("c152742caa38-dirty"),
            format!("{VERSION} (c152742caa38-dirty)"),
            "a commit rides in parentheses"
        );
    }

    #[test]
    fn the_commit_is_empty_or_twelve_hex_digits_with_an_optional_dirty_mark() {
        let hash = COMMIT.strip_suffix("-dirty").unwrap_or(COMMIT);
        assert!(
            COMMIT.is_empty() || (hash.len() == 12 && hash.bytes().all(|b| b.is_ascii_hexdigit())),
            "unexpected commit stamp {COMMIT:?}"
        );
    }
}
