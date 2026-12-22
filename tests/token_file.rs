#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicUsize, Ordering},
};

use alix::token_file::{TokenFileError, load_or_mint_token_in, read_token_in, token_file_in};
use proptest::prelude::*;

const PROFILE: &str = "[a-z][a-z0-9-]{0,15}";
const TOKEN: &str = "[0-9a-f]{32}";
const EXAMPLE: &str = "0123456789abcdef0123456789abcdef";
const SENTINEL: &str = "PRIVATE_PAYLOAD_7Q9Z";

fn canonical(token: &str) -> String {
    format!("token = \"{token}\"\n")
}

fn is_token(bytes: &[u8]) -> bool {
    bytes.len() == 32 && bytes.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

struct Scratch {
    root: PathBuf,
    data: PathBuf,
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

// Include directories so even creating an empty parent during a read is visible.
#[derive(Debug, PartialEq, Eq)]
struct Entry {
    path: PathBuf,
    bytes: Option<Vec<u8>>,
    #[cfg(unix)]
    mode: u32,
}

fn snapshot(dir: &Path) -> Vec<Entry> {
    let mut entries = Vec::new();
    for child in fs::read_dir(dir).unwrap() {
        let child = child.unwrap();
        let path = child.path();
        let kind = child.file_type().unwrap();
        if kind.is_dir() {
            entries.extend(snapshot(&path));
        }
        entries.push(Entry {
            bytes: kind.is_file().then(|| fs::read(&path).unwrap()),
            path,
            #[cfg(unix)]
            mode: child.metadata().unwrap().permissions().mode(),
        });
    }
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    entries
}

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let root = env::temp_dir().join(format!("alix-token-{}-{id}", process::id()));
            match fs::create_dir(&root) {
                Ok(()) => {
                    return Self {
                        data: root.join("Nested/Data Folder"),
                        root,
                    };
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("could not create {root:?}: {e}"),
            }
        }
    }

    // Keep the fixture independent of the path function being tested.
    fn path(&self, profile: &str) -> PathBuf {
        self.data.join("tokens").join(profile)
    }

    fn seed(&self, profile: &str, bytes: &[u8]) {
        let path = self.path(profile);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        #[cfg(unix)]
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    }

    fn unchanged<T>(&self, call: impl FnOnce() -> T) -> T {
        let before = snapshot(&self.root);
        let result = call();
        assert_eq!(snapshot(&self.root), before);
        result
    }

    fn check_existing(&self, profile: &str, token: &str) {
        let read = self
            .unchanged(|| read_token_in(&self.data, profile))
            .unwrap();
        assert_eq!(read.as_deref(), Some(token));
        let loaded = self
            .unchanged(|| load_or_mint_token_in(&self.data, profile))
            .unwrap();
        assert_eq!(loaded, token);
    }

    fn check_mint(&self, profile: &str) -> String {
        let path = self.path(profile);
        let other_files = || {
            snapshot(&self.root)
                .into_iter()
                .filter(|e| e.bytes.is_some() && e.path != path)
                .collect::<Vec<_>>()
        };

        let before = other_files();
        let token = load_or_mint_token_in(&self.data, profile).unwrap();
        assert!(is_token(token.as_bytes()));
        assert_eq!(other_files(), before);
        assert_eq!(fs::read(&path).unwrap(), canonical(&token).as_bytes());
        #[cfg(unix)]
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        self.check_existing(profile, &token);
        token
    }

    fn check_rejection(&self, profile: &str, expected: Failure, bytes: &[u8]) {
        let path = self.path(profile);
        for error in [
            self.unchanged(|| read_token_in(&self.data, profile))
                .unwrap_err(),
            self.unchanged(|| load_or_mint_token_in(&self.data, profile))
                .unwrap_err(),
        ] {
            let (kind, reported) = match &error {
                TokenFileError::Malformed { path } => (Failure::Malformed, path),
                TokenFileError::Exposed { path } => (Failure::Exposed, path),
                TokenFileError::Unreadable { path, .. } => (Failure::Unreadable, path),
            };
            assert_eq!(kind, expected, "{error:?}");
            assert_eq!(reported, &path);
            let display = error.to_string();
            assert!(!display.contains(['\r', '\n']));
            assert!(!display.ends_with('.'));
            let location = path.display().to_string();
            assert!(display.contains(&location), "{display}");
            if kind != Failure::Unreadable {
                let debug = format!("{error:?}");
                for message in [display, debug] {
                    assert!(!message.contains(SENTINEL));
                    for run in bytes.windows(32).filter(|run| is_token(run)) {
                        assert!(!message.contains(std::str::from_utf8(run).unwrap()));
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Failure {
    Malformed,
    Exposed,
    Unreadable,
}

fn check_valid(bytes: &[u8], token: &str) {
    let scratch = Scratch::new();
    scratch.seed("manual", bytes);
    scratch.check_existing("manual", token);
}

fn check_malformed(bytes: &[u8]) {
    let scratch = Scratch::new();
    scratch.seed("broken", bytes);
    scratch.check_rejection("broken", Failure::Malformed, bytes);
}

proptest! {
    #[test]
    fn path_is_a_pure_join_and_mint_survives_reload(profile in PROFILE) {
        let scratch = Scratch::new();
        let path = scratch.unchanged(|| token_file_in(&scratch.data, &profile));
        prop_assert_eq!(path, scratch.path(&profile));
        scratch.check_mint(&profile);
    }

    #[test]
    fn profiles_have_independent_files(
        (first, second) in (PROFILE, PROFILE).prop_filter("distinct profiles", |(a, b)| a != b),
    ) {
        let scratch = Scratch::new();
        let original = scratch.check_mint(&first);
        let missing = scratch.unchanged(|| read_token_in(&scratch.data, &second)).unwrap();
        prop_assert_eq!(missing, None);
        let other = scratch.check_mint(&second);
        scratch.check_existing(&first, &original);

        // Changing just one file tests independence without assuming random draws never collide.
        scratch.seed(&first, SENTINEL.as_bytes());
        scratch.check_existing(&second, &other);
        scratch.check_rejection(&first, Failure::Malformed, SENTINEL.as_bytes());
    }

    #[test]
    fn hand_written_toml_is_preserved(
        token in TOKEN,
        key in prop::sample::select(vec!["token", "\"token\"", "'token'"]),
        quote in prop::sample::select(vec!["\"", "'"]),
        space in "[ \\t]{0,4}",
        newline in prop::sample::select(vec!["\n", "\r\n"]),
        final_newline in any::<bool>(),
    ) {
        let end = if final_newline { newline } else { "" };
        let text = format!(
            "# {SENTINEL}{newline}{newline}{space}{key}{space}={space}{quote}{token}{quote} # note{end}"
        );
        check_valid(text.as_bytes(), &token);
    }

    #[test]
    fn wrong_length_hex_is_rejected(value in "[0-9a-f]{0,31}|[0-9a-f]{33,80}") {
        check_malformed(format!("# {SENTINEL}\n{}", canonical(&value)).as_bytes());
    }

    #[test]
    fn one_bad_character_anywhere_is_rejected(
        mut token in TOKEN,
        position in 0..32usize,
        bad in prop::sample::select(vec!['A', 'F', 'g', 'z', '/', ':', '`', ' ', 'é', '０']),
    ) {
        token.replace_range(position..=position, &bad.to_string());
        check_malformed(format!("# {SENTINEL}\n{}", canonical(&token)).as_bytes());
    }

    #[test]
    fn extra_keys_cannot_expose_either_secret(
        token in TOKEN,
        extra in TOKEN,
        key in "extra[a-z0-9_]{0,12}",
        first in any::<bool>(),
    ) {
        let field = format!("{key} = \"{extra}\" # {SENTINEL}\n");
        let original = canonical(&token);
        let text = if first { field + &original } else { original + &field };
        check_malformed(text.as_bytes());
    }
}

#[test]
fn missing_data_folder_tokens_folder_and_file_are_created_only_on_mint() {
    for existing in [None, Some(""), Some("tokens")] {
        let scratch = Scratch::new();
        if let Some(dir) = existing {
            fs::create_dir_all(scratch.data.join(dir)).unwrap();
        }
        let result = scratch
            .unchanged(|| read_token_in(&scratch.data, "a"))
            .unwrap();
        assert_eq!(result, None);
        scratch.check_mint("a");
    }
}

#[test]
fn shortest_and_longest_profile_names_are_used_verbatim() {
    let scratch = Scratch::new();
    for profile in ["a", "a1234567890-bcde"] {
        scratch.check_mint(profile);
        assert_eq!(
            scratch.unchanged(|| token_file_in(&scratch.data, profile)),
            scratch.path(profile)
        );
    }
}

#[test]
fn hand_written_line_endings_comments_and_blank_lines() {
    for text in [
        format!("token = \"{EXAMPLE}\""),
        format!("token = \"{EXAMPLE}\"\r\n"),
        format!("\n\ntoken = \"{EXAMPLE}\"\n\n"),
        format!("# {SENTINEL}\n{}", canonical(EXAMPLE)),
        format!("# token = \"{}\"\n{}", "f".repeat(32), canonical(EXAMPLE)),
    ] {
        check_valid(text.as_bytes(), EXAMPLE);
    }
}

#[test]
fn length_and_alphabet_boundaries() {
    for digit in ['0', '9', 'a', 'f'] {
        let token = digit.to_string().repeat(32);
        check_valid(canonical(&token).as_bytes(), &token);
    }
    for token in [
        String::new(),
        "0".repeat(31),
        "f".repeat(33),
        EXAMPLE.to_uppercase(),
        format!("g{}", &EXAMPLE[1..]),
        format!("{}F", &EXAMPLE[..31]),
        format!("{}é", &EXAMPLE[..30]),
        format!("{SENTINEL:0<32}"),
    ] {
        check_malformed(canonical(&token).as_bytes());
    }
}

#[test]
fn malformed_toml_and_wrong_schema() {
    for text in [
        String::new(),
        format!("# only a comment {SENTINEL}\n"),
        format!("not TOML {SENTINEL}"),
        format!("token = \"{EXAMPLE}\"\nversion = 1\n"),
        "token = 1234".to_owned(),
        format!("token = [\"{EXAMPLE}\"]"),
        format!("Token = \"{EXAMPLE}\""),
        format!("[profile]\ntoken = \"{EXAMPLE}\""),
        format!("other = \"{SENTINEL}\""),
        canonical(EXAMPLE).repeat(2),
        format!("token = \"{EXAMPLE}{SENTINEL}"),
    ] {
        check_malformed(text.as_bytes());
    }
}

#[test]
fn invalid_utf8_is_malformed_even_in_an_otherwise_valid_comment() {
    check_malformed(b"\xff");
    let mut bytes = format!("{}# {SENTINEL} ", canonical(EXAMPLE)).into_bytes();
    bytes.push(0x80);
    check_malformed(&bytes);
}

#[test]
fn directory_at_token_path_is_unreadable() {
    let scratch = Scratch::new();
    fs::create_dir_all(scratch.path("a")).unwrap();
    scratch.check_rejection("a", Failure::Unreadable, &[]);
}

#[test]
fn regular_file_blocking_a_parent_is_unreadable_at_the_full_token_path() {
    let scratch = Scratch::new();
    fs::create_dir_all(&scratch.data).unwrap();
    fs::write(scratch.data.join("tokens"), SENTINEL).unwrap();
    scratch.check_rejection("a", Failure::Unreadable, &[]);

    let scratch = Scratch::new();
    fs::write(scratch.root.join("Nested"), SENTINEL).unwrap();
    scratch.check_rejection("a", Failure::Unreadable, &[]);
}

#[cfg(unix)]
mod unix {
    use super::*;

    struct RestoreMode(PathBuf);

    impl Drop for RestoreMode {
        fn drop(&mut self) {
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o600));
        }
    }

    fn check_mode(mode: u32, bytes: &[u8], token: Option<&str>) {
        let scratch = Scratch::new();
        scratch.seed("mode", bytes);
        let restore = RestoreMode(scratch.path("mode"));
        fs::set_permissions(&restore.0, fs::Permissions::from_mode(mode)).unwrap();
        if mode & 0o077 != 0 {
            scratch.check_rejection("mode", Failure::Exposed, bytes);
        } else if let Some(token) = token {
            scratch.check_existing("mode", token);
        } else {
            scratch.check_rejection("mode", Failure::Malformed, bytes);
        }
    }

    #[test]
    fn owner_permissions_and_special_bits_do_not_disqualify_a_private_file() {
        let text = format!("# {SENTINEL}\n{}", canonical(EXAMPLE));
        for mode in [0o400, 0o500, 0o600, 0o700, 0o1600] {
            check_mode(mode, text.as_bytes(), Some(EXAMPLE));
        }
    }

    #[test]
    fn each_group_or_other_bit_takes_precedence_over_content() {
        let text = format!("# {SENTINEL}\n{}", canonical(EXAMPLE));
        for mode in [0o644, 0o640, 0o620, 0o610, 0o604, 0o602, 0o601] {
            check_mode(mode, text.as_bytes(), Some(EXAMPLE));
            check_mode(mode, SENTINEL.as_bytes(), None);
            check_mode(mode, b"\xff", None);
        }
    }

    proptest! {
        #[test]
        fn only_group_and_other_bits_determine_exposure(mode in 0o400u32..=0o777, token in TOKEN) {
            let text = format!("# {SENTINEL}\n{}", canonical(&token));
            check_mode(mode, text.as_bytes(), Some(&token));
            check_mode(mode, format!("bad = \"{token}\" # {SENTINEL}").as_bytes(), None);
        }
    }
}

#[test]
fn display_names_the_path_literally_even_where_debug_escapes_it() {
    let mut scratch = Scratch::new();
    #[cfg(unix)]
    scratch.data.push("Course \"A\"");
    #[cfg(not(unix))]
    scratch.data.push("Course A");
    scratch.seed("main", b"");
    let path = scratch.path("main");

    let error = read_token_in(&scratch.data, "main").unwrap_err();

    assert!(
        matches!(&error, TokenFileError::Malformed { path: reported } if *reported == path),
        "{error:?}"
    );
    let display = error.to_string();
    assert!(display.contains(&path.display().to_string()), "{display}");
}
