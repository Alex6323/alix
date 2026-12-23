//! End-to-end CLI integration tests: each runs the built `alix` binary as a
//! subprocess against temp decks and a temp state root, asserting on exit
//! status and output. Unlike `tests/calibrate.rs` these are fully deterministic
//! (no real Claude) so they run in CI on every `make check`.
//!
//! A recurring property here is that a damaged progress document fails *safely*:
//! the command errors and the document on disk is left exactly as it was, never
//! silently overwritten with an empty store.
//!
//! Unix-only: the fake AI backend is a `/bin/sh` script. The Windows CI job
//! runs the lib persistence suites instead.
#![cfg(unix)]

use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
};

/// `path()` is a folder inside the temp folder it owns, never that folder
/// itself: a test whose `path()` is a workspace then has a private folder
/// above it for the profile's decks root.
struct TempDir {
    _outer: tempfile::TempDir,
    inner: PathBuf,
}

impl TempDir {
    fn new() -> std::io::Result<Self> {
        Self::inside(tempfile::TempDir::new()?)
    }

    fn new_in(dir: impl AsRef<Path>) -> std::io::Result<Self> {
        Self::inside(tempfile::TempDir::new_in(dir)?)
    }

    fn inside(outer: tempfile::TempDir) -> std::io::Result<Self> {
        let inner = outer.path().join("fixture");
        std::fs::create_dir(&inner)?;
        Ok(Self {
            _outer: outer,
            inner,
        })
    }

    fn path(&self) -> &Path {
        &self.inner
    }
}

/// Runs `alix <args...>` and returns its captured output. The child's `HOME` and
/// XDG dirs are pointed at a throwaway temp dir, so the suite never reads the
/// developer's real `~/.config/alix` or platform data dir — it's hermetic.
fn alix(args: &[&str]) -> Output {
    let home = TempDir::new().unwrap();
    Command::new(env!("CARGO_BIN_EXE_alix"))
        .args(args)
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path())
        .env("XDG_DATA_HOME", home.path())
        .output()
        .expect("failed to run the alix binary")
}

/// Like [`alix`], but run from `cwd`, so a relative deck argument resolves the
/// way it does when someone runs alix from inside their decks folder. The home
/// is caller-supplied so two spellings can be compared without the per-run
/// temp home leaking into the output.
fn alix_in(cwd: &Path, home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_alix"))
        .args(args)
        .current_dir(cwd)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home)
        .env("XDG_DATA_HOME", home)
        .env("XDG_STATE_HOME", home)
        .output()
        .expect("failed to run the alix binary")
}

/// Like [`alix`], but with a caller-supplied (long-lived) home directory
/// instead of an ephemeral one — for a test that needs to inspect what landed
/// in the default decks/config dir, or re-invoke against the same state — plus
/// arbitrary extra env vars overlaid last. Used to make an external-binary
/// dependency (e.g. `wormhole`) deterministically absent via a stripped `PATH`,
/// without touching this test process's own environment.
fn alix_env(args: &[&str], home: &Path, extra_env: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_alix"));
    cmd.args(args)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home)
        .env("XDG_DATA_HOME", home)
        // Pinned like the other three: left unset, the state directory falls
        // back to the developer's real `$HOME/.local/state` on Linux while
        // `test_state_dir` points at the data directory, and the two disagree.
        .env("XDG_STATE_HOME", home);
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    cmd.output().expect("failed to run the alix binary")
}

fn raw_alix_env(args: &[&str], home: &Path, extra_env: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_alix"));
    cmd.args(args)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home)
        .env("XDG_DATA_HOME", home)
        .env("XDG_STATE_HOME", home);
    for (key, value) in extra_env {
        cmd.env(key, value);
    }
    cmd.output().expect("failed to run the alix binary")
}

/// Runs one command with an explicit, public-CLI-created default profile.
fn alix_for(decks_root: &Path, args: &[&str]) -> Output {
    alix_for_with_settings(decks_root, "", args)
}

/// Runs one command with an explicit root and explicit profile settings.
fn alix_for_with_settings(decks_root: &Path, settings: &str, args: &[&str]) -> Output {
    let home = TempDir::new().unwrap();
    install_profile_fixture(home.path(), "main", decks_root, settings);
    raw_alix_env(args, home.path(), &[])
}

/// Creates the profile fixture through the public CLI and returns its name.
fn add_profile(home: &Path, name: &str, decks_root: &Path) -> String {
    let output = raw_alix_env(
        &[
            "profile",
            "add",
            name,
            "--decks-root",
            decks_root.to_str().unwrap(),
        ],
        home,
        &[],
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    name.to_string()
}

/// Builds a local server command after creating its fixture through
/// `profile add`; tests may then layer only the settings they exercise.
fn profile_server_command(
    home: &Path,
    name: &str,
    decks_root: &Path,
    settings: &str,
    launch_args: &[&str],
) -> Command {
    install_profile_fixture(home, name, decks_root, settings);
    let mut command = Command::new(env!("CARGO_BIN_EXE_alix"));
    command
        .args(["--port", "0", "--local"])
        .args(launch_args)
        .args(["profile", name])
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home)
        .env("XDG_DATA_HOME", home)
        .env("XDG_STATE_HOME", home);
    command
}

/// A decks root is never itself a workspace, so a profile that has to own a
/// workspace is rooted at the folder above it.
fn decks_root_owning(owned: &Path) -> &Path {
    if !owned.join("alix.toml").exists() {
        return owned;
    }
    let above = owned.parent().unwrap();
    assert_ne!(
        std::env::temp_dir().canonicalize().unwrap(),
        above.canonicalize().unwrap(),
        "a workspace fixture needs a folder of its own above it, or the profile would own the whole temp folder: {}",
        owned.display()
    );
    above
}

fn add_profile_owning(home: &Path, name: &str, owned: &Path) -> String {
    add_profile(home, name, decks_root_owning(owned))
}

fn install_profile_fixture(home: &Path, name: &str, owned: &Path, settings: &str) {
    let decks_root = decks_root_owning(owned);
    add_profile(home, name, decks_root);
    let profile = test_config_dir(home)
        .join("profiles")
        .join(format!("{name}.toml"));
    std::fs::write(
        profile,
        format!(
            "decks_root = {:?}\n\n{settings}",
            decks_root.canonicalize().unwrap()
        ),
    )
    .unwrap();
}

fn test_config_dir(home: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        home.join("Library/Application Support/alix")
    }
    #[cfg(not(target_os = "macos"))]
    {
        home.join("alix")
    }
}

fn test_state_dir(home: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        home.join("Library/Application Support/alix")
    }
    #[cfg(not(target_os = "macos"))]
    {
        home.join("alix")
    }
}

struct RunningServer(std::process::Child);

impl std::ops::Deref for RunningServer {
    type Target = std::process::Child;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for RunningServer {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Served {
    port: u16,
    token: String,
}

fn served_at(url: &str) -> Served {
    let (base, token) = url
        .split_once("/?token=")
        .expect("the printed address carries the profile token");
    let port = base
        .strip_prefix("http://127.0.0.1:")
        .and_then(|value| value.parse::<u16>().ok())
        .expect("the printed address carries a port");
    Served {
        port,
        token: token.to_string(),
    }
}

fn take_server_port(child: &mut std::process::Child) -> Served {
    served_at(&take_server_url(child))
}

fn take_server_url(child: &mut std::process::Child) -> String {
    use std::io::BufRead;

    let stdout = child.stdout.take().expect("stdout was piped");
    let line = std::io::BufReader::new(stdout)
        .lines()
        .map_while(Result::ok)
        .find(|line| line.contains("http://127.0.0.1:"))
        .expect("the server never printed its URL");
    let start = line.find("http://127.0.0.1:").unwrap();
    line[start..].split_whitespace().next().unwrap().to_string()
}

#[cfg(target_os = "linux")]
fn take_printed_server_url(child: &mut std::process::Child) -> String {
    use std::io::BufRead;

    let stdout = child.stdout.take().expect("stdout was piped");
    let line = std::io::BufReader::new(stdout)
        .lines()
        .map_while(Result::ok)
        .find(|line| line.contains("http://"))
        .expect("the server never printed its URL");
    let start = line.find("http://").unwrap();
    line[start..].split_whitespace().next().unwrap().to_string()
}

fn server_request(served: &Served, method: &str, path: &str, body: &str) -> Vec<u8> {
    server_request_with(served.port, Some(&served.token), method, path, body)
}

fn server_request_with(
    port: u16,
    token: Option<&str>,
    method: &str,
    path: &str,
    body: &str,
) -> Vec<u8> {
    use std::io::{Read, Write};

    let authorization = token
        .map(|token| format!("Authorization: Bearer {token}\r\n"))
        .unwrap_or_default();
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port))
        .expect("failed to connect to the served port");
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{authorization}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .expect("failed to send the request");
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    response
}

fn free_local_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[cfg(target_os = "linux")]
fn linux_listening_ipv4_address_for_port(child: &std::process::Child, port: u16) -> String {
    let sockets = std::fs::read_to_string(format!("/proc/{}/net/tcp", child.id())).unwrap();
    let port = format!(":{port:04X}");
    sockets
        .lines()
        .skip(1)
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let _slot = fields.next()?;
            let address = fields.next()?;
            let _remote = fields.next()?;
            let state = fields.next()?;
            (state == "0A" && address.ends_with(&port))
                .then(|| address.split(':').next().unwrap().to_string())
        })
        .next()
        .unwrap_or_else(|| panic!("process {} has no listening socket on {port}", child.id()))
}

/// Writes `contents` to `dir/name` and returns its path as a string.
#[test]
fn version_prints_the_version_and_the_build_commit() {
    let out = alix(&["--version"]);
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim_end(),
        format!("alix {}", alix::long_version())
    );
}

#[test]
fn make_web_launches_the_selected_or_default_profile() {
    let makefile = include_str!("../Makefile");
    assert!(
        makefile.contains("PROFILE_ARGS = $(if $(PROFILE),profile $(PROFILE),)"),
        "the web target must omit the named-profile arguments when PROFILE is empty"
    );
    assert!(
        makefile.contains("cargo run -- --port 7780 --local $(PROFILE_ARGS)"),
        "the web target must use PROFILE_ARGS"
    );
    assert!(
        makefile.contains("cargo run -- --port 7780 --local --log http $(PROFILE_ARGS)"),
        "the web-debug target must use PROFILE_ARGS"
    );
    assert!(
        makefile.contains("PROFILE=study make web")
            && !makefile.contains("make web ARGS=")
            && makefile.contains("FLUTTER_DEFINES = $(if $(TIMING)"),
        "PROFILE names the profile; the Flutter timing switch is TIMING"
    );
    for (variable, value, timed) in [("TIMING", "1", true), ("PROFILE", "study", false)] {
        let dry_run = Command::new("make")
            .args(["--no-print-directory", "-n", "desktop"])
            .env_remove("TIMING")
            .env_remove("PROFILE")
            .env(variable, value)
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .unwrap();
        assert!(dry_run.status.success(), "{}", stderr(&dry_run));
        assert_eq!(
            timed,
            stdout(&dry_run).contains("--dart-define=ALIX_PROFILE=true"),
            "{variable}={value}: {}",
            stdout(&dry_run)
        );
    }

    let home = TempDir::new().unwrap();
    let main_root = home.path().join("main-decks");
    let study_root = home.path().join("study-decks");
    std::fs::create_dir_all(&main_root).unwrap();
    std::fs::create_dir_all(&study_root).unwrap();
    install_profile_fixture(home.path(), "main", &main_root, "");
    install_profile_fixture(home.path(), "study", &study_root, "");

    for (profile, expected_profile, expected) in [
        ("", "main", vec!["--port", "7780", "--local"]),
        (
            "study",
            "study",
            vec!["--port", "7780", "--local", "profile", "study"],
        ),
    ] {
        let dry_run = Command::new("make")
            .args(["--no-print-directory", "-n", "web"])
            .env_remove("TIMING")
            .env("PROFILE", profile)
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .unwrap();
        assert!(dry_run.status.success(), "{}", stderr(&dry_run));
        let command = stdout(&dry_run);
        let (_, arguments) = command
            .trim()
            .split_once(" -- ")
            .expect("the dry-run command must contain cargo's argument separator");
        let arguments = arguments.split_whitespace().collect::<Vec<_>>();
        assert_eq!(expected, arguments, "PROFILE={profile:?}");

        let run_port = free_local_port();
        let mut run_arguments = arguments
            .iter()
            .map(|arg| (*arg).to_string())
            .collect::<Vec<_>>();
        let port_index = run_arguments
            .iter()
            .position(|arg| arg == "--port")
            .expect("the web command fixes its development port")
            + 1;
        run_arguments[port_index] = run_port.to_string();

        let child = Command::new(env!("CARGO_BIN_EXE_alix"))
            .args(&run_arguments)
            .env("HOME", home.path())
            .env("XDG_CONFIG_HOME", home.path())
            .env("XDG_DATA_HOME", home.path())
            .env("XDG_STATE_HOME", home.path())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut server = RunningServer(child);
        let url = take_server_url(&mut server);
        assert!(url.contains(&format!(":{run_port}/")), "{url}");
        let response = server_request(&served_at(&url), "GET", "/api/version", "");
        let body = response
            .split(|byte| *byte == b'\n')
            .skip_while(|line| *line != b"\r")
            .nth(1)
            .expect("the version response has a body");
        let json: serde_json::Value = serde_json::from_slice(body).unwrap();
        assert_eq!(expected_profile, json["profile"], "{json}");
    }
}

#[test]
fn profile_add_help_describes_the_lowest_unused_port() {
    let out = alix(&["profile", "add", "--help"]);
    let text = stdout(&out);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        text.contains("lowest port no other profile holds, starting at 7777"),
        "help did not describe automatic port allocation: {text}"
    );
    assert!(
        !text.contains("[serve]") && !text.contains("default (7777)"),
        "help still described the removed shared port default: {text}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn profile_add_rejects_existing_name_and_used_port_before_asking_for_a_root() {
    let home = TempDir::new().unwrap();
    let main_root = home.path().join("main-root");
    add_profile(home.path(), "main", &main_root);

    for (command, expected) in [
        ("profile add main", "profile `main` already exists"),
        (
            "profile add study --port 7777",
            "port 7777 is already used by profile `main`",
        ),
    ] {
        let out = Command::new("script")
            .args([
                "-q",
                "-e",
                "-c",
                &format!("\"$ALIX_BIN\" {command}"),
                "/dev/null",
            ])
            .env("ALIX_BIN", env!("CARGO_BIN_EXE_alix"))
            .env("HOME", home.path())
            .env("XDG_CONFIG_HOME", home.path())
            .env("XDG_DATA_HOME", home.path())
            .env("XDG_STATE_HOME", home.path())
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let text = format!("{}{}", stdout(&out), stderr(&out));
        assert!(!out.status.success(), "{command}: {text}");
        assert!(text.contains(expected), "{command}: {text}");
        assert!(!text.contains("Decks root"), "{command}: {text}");
    }
}

#[test]
fn profile_network_and_tutorial_docs_match_runtime() {
    let security = include_str!("../docs/security/README.md");
    let api = include_str!("../docs/API.md");
    assert!(
        security.contains("The server binds to `0.0.0.0` by default")
            && security.contains("`--local` binds only to `127.0.0.1`"),
        "the threat model must describe the default LAN bind and local override"
    );
    assert!(
        api.contains("`tutorial/profiles/<name>/` under the platform data root")
            && !api.contains("one shared by every other launch"),
        "the API manual must describe one tutorial folder per profile"
    );
    assert!(
        api.contains("else the loopback URL, which also carries `?token=<t>`"),
        "PairDto.url must document authentication on local launches"
    );
}

fn write(dir: &Path, name: &str, contents: &str) -> String {
    let path = dir.join(name);
    std::fs::write(&path, contents).unwrap();
    path.to_str().unwrap().to_string()
}

fn deck_store(deck: &str) -> alix::store::Store {
    let deck = Path::new(deck);
    alix::state::open_store(deck, &alix::workspace::content_root(deck)).unwrap()
}

fn decks_store(decks: &[&str]) -> alix::store::Store {
    let paths = decks.iter().map(PathBuf::from).collect::<Vec<_>>();
    let root = alix::assemble::store_path_for(&paths).expect("the decks share a folder");
    alix::state::open_stores(&paths, &root).unwrap()
}

/// A topic result written as a sitting records it, without a standing.
fn record_topic_result(store: &mut alix::store::Store, deck_id: &str, topic_id: &str, pass: bool) {
    let record = alix::store::SittingRecord {
        topics: vec![alix::store::TopicRecord {
            topic_id: topic_id.to_string(),
            fingerprint: String::new(),
            pass,
        }],
        ..Default::default()
    };
    store.record_sitting(
        deck_id,
        &[],
        &record,
        1,
        false,
        &alix::store::ExamStamp::default(),
    );
}

fn augmentation_text(deck: &str) -> String {
    let deck = alix::deck::Deck::load(deck).unwrap();
    let deck_id = deck.deck_token.as_deref().unwrap();
    let path = alix::workspace::WorkspaceFiles::for_deck(&deck.path).augment_for(deck_id);
    std::fs::read_to_string(path).unwrap()
}

fn write_progress_document(
    state_root: &Path,
    deck_id: &str,
    subject: &str,
    cards: &str,
) -> PathBuf {
    let path = alix::state::UserFiles::new(state_root).progress_for(deck_id);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        format!(
            "{{\"version\":1,\"deck_id\":\"{deck_id}\",\"subject\":\"{subject}\",\
             \"revision\":1,\"cards\":{{{cards}}},\
             \"writer\":null}}"
        ),
    )
    .unwrap();
    path
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn tree_bytes(root: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, files: &mut std::collections::BTreeMap<PathBuf, Vec<u8>>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries = entries.flatten().collect::<Vec<_>>();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, files);
            } else if path.is_file() {
                files.insert(
                    path.strip_prefix(root).unwrap().to_path_buf(),
                    std::fs::read(path).unwrap(),
                );
            }
        }
    }

    let mut files = std::collections::BTreeMap::new();
    walk(root, root, &mut files);
    files
}

const VALID_DECK: &str = "---\nformat-version: 1\nid: \"deck-mathdeck\"\n---\n## What is 2 + 2?\n4\n<!-- id: card-math1 -->\n";

#[test]
fn profile_add_list_and_remove_are_hermetic() {
    let home = TempDir::new().unwrap();
    let decks = home.path().join("decks-x");
    let decks = decks.to_str().unwrap();

    let added = alix_env(
        &[
            "profile",
            "add",
            "x",
            "--decks-root",
            decks,
            "--port",
            "7002",
        ],
        home.path(),
        &[],
    );
    assert!(added.status.success(), "stderr: {}", stderr(&added));
    // `directories` resolves the config dir per platform: XDG_CONFIG_HOME
    // (redirected to the temp home) on Linux, Library/... under HOME on macOS.
    // Hermeticity holds on both; only the asserted path differs.
    #[cfg(target_os = "macos")]
    let profile = home
        .path()
        .join("Library/Application Support/alix/profiles/x.toml");
    #[cfg(not(target_os = "macos"))]
    let profile = home.path().join("alix/profiles/x.toml");
    assert!(profile.exists());

    let listed = alix_env(&["profile", "list"], home.path(), &[]);
    assert!(listed.status.success(), "stderr: {}", stderr(&listed));
    assert!(stdout(&listed).contains("x"), "stdout: {}", stdout(&listed));
    assert!(
        stdout(&listed).contains("7002"),
        "stdout: {}",
        stdout(&listed)
    );

    let tutorial = test_state_dir(home.path()).join("tutorial");
    for folder in ["profiles/x", "default"] {
        std::fs::create_dir_all(tutorial.join(folder)).unwrap();
        write(&tutorial.join(folder), "tutorial.md", VALID_DECK);
    }

    let removed = alix_env(&["profile", "remove", "x", "--yes"], home.path(), &[]);
    assert!(removed.status.success(), "stderr: {}", stderr(&removed));
    assert_eq!(
        (false, true),
        (
            tutorial.join("profiles/x").exists(),
            tutorial.join("default/tutorial.md").is_file()
        ),
        "(profile tutorial exists, default tutorial kept) after remove"
    );

    let listed = alix_env(&["profile", "list"], home.path(), &[]);
    assert!(listed.status.success(), "stderr: {}", stderr(&listed));
    assert!(
        stdout(&listed).contains("no profiles yet"),
        "stdout: {}",
        stdout(&listed)
    );
}

#[test]
fn profile_add_does_not_single_out_kids_with_a_lan_message() {
    let home = TempDir::new().unwrap();
    let adult = home.path().join("adult-decks");
    let kids = home.path().join("kids-decks");

    for args in [
        vec![
            "profile",
            "add",
            "adult",
            "--decks-root",
            adult.to_str().unwrap(),
        ],
        vec![
            "profile",
            "add",
            "kids",
            "--decks-root",
            kids.to_str().unwrap(),
            "--kids",
        ],
    ] {
        let out = raw_alix_env(&args, home.path(), &[]);
        assert!(out.status.success(), "{args:?}: {}", stderr(&out));
        assert!(
            !stdout(&out).contains("launches on your LAN"),
            "{args:?}: {}",
            stdout(&out)
        );
    }
}

#[cfg(unix)]
#[test]
fn the_renamed_profile_serves_and_the_old_name_is_unknown() {
    let home = TempDir::new().unwrap();
    let decks = home.path().join("decks");
    std::fs::create_dir_all(&decks).unwrap();
    write(&decks, "d.md", VALID_DECK);
    add_profile(home.path(), "main", &decks);

    let renamed = raw_alix_env(&["profile", "rename", "main", "study"], home.path(), &[]);
    assert!(renamed.status.success(), "{}", stderr(&renamed));

    let old = raw_alix_env(
        &["--port", "0", "--local", "profile", "main"],
        home.path(),
        &[],
    );
    assert!(!old.status.success());
    assert!(
        stderr(&old).contains("no profile `main`"),
        "{}",
        stderr(&old)
    );

    let mut command = Command::new(env!("CARGO_BIN_EXE_alix"));
    command
        .args(["--port", "0", "--local", "profile", "study"])
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path())
        .env("XDG_DATA_HOME", home.path())
        .env("XDG_STATE_HOME", home.path())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = RunningServer(command.spawn().expect("failed to spawn renamed profile"));
    let served = take_server_port(&mut child);
    let response = server_request(&served, "GET", "/api/version", "");
    let start = response
        .iter()
        .position(|byte| *byte == b'{')
        .unwrap_or_else(|| panic!("HTTP response has a JSON object: {response:?}"));
    let end = response
        .iter()
        .rposition(|byte| *byte == b'}')
        .map(|index| index + 1)
        .expect("HTTP response finishes its JSON object");
    let body = &response[start..end];
    let json: serde_json::Value = serde_json::from_slice(body).unwrap();
    assert_eq!("study", json["profile"], "{json}");

    let selected = server_request(&served, "POST", "/api/select", r#"{"deck":"d.md"}"#);
    assert!(
        selected.starts_with(b"HTTP/1.1 200"),
        "the restarted renamed profile must serve its stored decks root: {selected:?}"
    );
}

#[cfg(unix)]
#[test]
fn a_restart_serves_a_newly_configured_decks_root() {
    let home = TempDir::new().unwrap();
    let first = home.path().join("first");
    let second = home.path().join("second");
    std::fs::create_dir(&first).unwrap();
    std::fs::create_dir(&second).unwrap();
    write(&first, "first.md", VALID_DECK);
    write(
        &second,
        "second.md",
        &VALID_DECK.replace("deck-mathdeck", "deck-secondroot"),
    );
    add_profile(home.path(), "main", &first);

    let start = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_alix"));
        command
            .args(["--port", "0", "--local", "profile", "main"])
            .env("HOME", home.path())
            .env("XDG_CONFIG_HOME", home.path())
            .env("XDG_DATA_HOME", home.path())
            .env("XDG_STATE_HOME", home.path())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        RunningServer(command.spawn().expect("failed to spawn the profile"))
    };
    let select = |served: &Served, deck: &str| {
        server_request(
            served,
            "POST",
            "/api/select",
            &format!(r#"{{"deck":"{deck}"}}"#),
        )
    };

    let mut running = start();
    let served = take_server_port(&mut running);
    let profile = test_config_dir(home.path()).join("profiles/main.toml");
    let text = std::fs::read_to_string(&profile).unwrap();
    let rewritten = text
        .lines()
        .map(|line| {
            if line.starts_with("decks_root = ") {
                format!("decks_root = {:?}", second)
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    std::fs::write(&profile, rewritten).unwrap();

    assert!(select(&served, "first.md").starts_with(b"HTTP/1.1 200"));
    assert!(!select(&served, "second.md").starts_with(b"HTTP/1.1 200"));
    drop(running);

    let mut restarted = start();
    let served = take_server_port(&mut restarted);
    assert!(select(&served, "second.md").starts_with(b"HTTP/1.1 200"));
    assert!(!select(&served, "first.md").starts_with(b"HTTP/1.1 200"));
}

#[test]
fn profile_default_cli_sets_shows_and_clears_the_marker() {
    let home = TempDir::new().unwrap();
    let decks = home.path().join("decks-x");
    let decks = decks.to_str().unwrap();
    let added = alix_env(
        &["profile", "add", "x", "--decks-root", decks],
        home.path(),
        &[],
    );
    assert!(added.status.success(), "stderr: {}", stderr(&added));

    let show_automatic = alix_env(&["profile", "default"], home.path(), &[]);
    assert!(
        show_automatic.status.success(),
        "stderr: {}",
        stderr(&show_automatic)
    );
    assert_eq!("x\n", stdout(&show_automatic));

    let set = alix_env(&["profile", "default", "x"], home.path(), &[]);
    assert!(set.status.success(), "stderr: {}", stderr(&set));
    assert_eq!("default profile: x\n", stdout(&set));

    let show = alix_env(&["profile", "default"], home.path(), &[]);
    assert!(show.status.success(), "stderr: {}", stderr(&show));
    assert_eq!("x\n", stdout(&show));

    let clear = alix_env(&["profile", "default", "--clear"], home.path(), &[]);
    assert!(clear.status.success(), "stderr: {}", stderr(&clear));
    assert_eq!("default profile cleared\n", stdout(&clear));

    let show_cleared = alix_env(&["profile", "default"], home.path(), &[]);
    assert!(
        show_cleared.status.success(),
        "stderr: {}",
        stderr(&show_cleared)
    );
    assert_eq!("none\n", stdout(&show_cleared));

    let bare = raw_alix_env(&[], home.path(), &[]);
    assert!(!bare.status.success());
    assert!(
        stderr(&bare).contains("no default profile; set one with `alix profile default <name>`"),
        "{}",
        stderr(&bare)
    );
}

#[test]
fn profile_launch_reports_the_exact_missing_named_profile() {
    let home = TempDir::new().unwrap();

    let out = alix_env(&["profile", "missing"], home.path(), &[]);

    assert!(!out.status.success(), "stdout: {}", stdout(&out));
    assert!(
        stderr(&out).contains("no profile `missing`"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn config_lists_each_active_file_once_without_claiming_the_profile_uses_defaults() {
    let home = TempDir::new().unwrap();
    let decks = home.path().join("decks");
    add_profile(home.path(), "main", &decks);
    let config_dir = test_config_dir(home.path());
    let shared = config_dir.join("config.toml");
    let profile = config_dir.join("profiles/main.toml");
    std::fs::write(&shared, "[review]\nretention = 0.8\n").unwrap();

    let with_shared = raw_alix_env(&["config"], home.path(), &[]);
    assert!(
        with_shared.status.success(),
        "stderr: {}",
        stderr(&with_shared)
    );
    let text = stdout(&with_shared);
    assert_eq!(1, text.matches(shared.to_str().unwrap()).count(), "{text}");
    assert_eq!(1, text.matches(profile.to_str().unwrap()).count(), "{text}");

    std::fs::remove_file(&shared).unwrap();
    let profile_only = raw_alix_env(&["config"], home.path(), &[]);
    assert!(
        profile_only.status.success(),
        "stderr: {}",
        stderr(&profile_only)
    );
    let text = stdout(&profile_only);
    assert!(!text.contains("no config file"), "{text}");
    assert_eq!(1, text.matches(profile.to_str().unwrap()).count(), "{text}");
}

#[test]
fn profile_list_marks_the_default() {
    let home = TempDir::new().unwrap();
    add_profile(home.path(), "main", &home.path().join("main-decks"));
    add_profile(home.path(), "other", &home.path().join("other-decks"));

    let out = raw_alix_env(&["profile", "list"], home.path(), &[]);

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let text = stdout(&out);
    let main = text.lines().find(|line| line.contains("main")).unwrap();
    let other = text.lines().find(|line| line.contains("other")).unwrap();
    assert!(main.starts_with("* "), "default row is not marked: {text}");
    assert!(other.starts_with("  "), "non-default row is marked: {text}");
}

fn set_profile_port(home: &Path, name: &str, port: u16) {
    let path = test_config_dir(home)
        .join("profiles")
        .join(format!("{name}.toml"));
    let text = std::fs::read_to_string(&path).unwrap();
    let rewritten: Vec<String> = text
        .lines()
        .map(|line| {
            if line.starts_with("port = ") {
                format!("port = {port}")
            } else {
                line.to_string()
            }
        })
        .collect();
    std::fs::write(&path, rewritten.join("\n") + "\n").unwrap();
}

fn listed_row<'a>(text: &'a str, name: &str) -> &'a str {
    text.lines()
        .find(|line| line[2..].starts_with(&format!("{name} ")))
        .unwrap_or_else(|| panic!("no row for {name}: {text}"))
}

#[test]
fn the_listing_marks_a_running_profile_and_prints_no_token() {
    let home = TempDir::new().unwrap();
    add_profile(home.path(), "main", &home.path().join("main-decks"));
    add_profile(home.path(), "other", &home.path().join("other-decks"));
    let stopped_token = "fedcba9876543210fedcba9876543210";
    write_token_file(home.path(), "other", stopped_token);
    let (_server, served) = start_local_profile(home.path(), "main");
    set_profile_port(home.path(), "main", served.port);

    let out = raw_alix_env(&["profile", "list"], home.path(), &[]);

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let text = stdout(&out);
    assert!(text.lines().next().unwrap().contains(" state "), "{text}");
    assert!(listed_row(&text, "main").contains(" running "), "{text}");
    assert!(listed_row(&text, "other").contains(" stopped "), "{text}");
    let everything = format!("{text}{}", stderr(&out));
    for token in [served.token.as_str(), stopped_token] {
        assert!(
            !everything.contains(token),
            "a token is printed: {everything}"
        );
    }
}

#[test]
fn the_listing_calls_a_port_held_by_another_program_not_running() {
    use std::io::{BufRead, Write};

    let home = TempDir::new().unwrap();
    add_profile(home.path(), "main", &home.path().join("main-decks"));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    set_profile_port(home.path(), "main", address.port());
    let other_program = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
        let mut request_line = String::new();
        reader.read_line(&mut request_line).unwrap();
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap() > 0 && line != "\r\n" {
            line.clear();
        }
        let body = "hello";
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        request_line
    });

    let out = raw_alix_env(&["profile", "list"], home.path(), &[]);

    drop(std::net::TcpStream::connect(address));
    let request_line = other_program.join().unwrap();
    assert_eq!(
        "GET /health HTTP/1.1\r\n", request_line,
        "the probe reached the port"
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let text = stdout(&out);
    assert!(listed_row(&text, "main").contains(" stopped "), "{text}");
}

fn paired_port_and_token(text: &str) -> (u16, String) {
    let line = text
        .lines()
        .find(|line| line.starts_with("Or pair the app with:"))
        .unwrap_or_else(|| panic!("no pairing line: {text}"));
    let words: Vec<&str> = line.split_whitespace().collect();
    let after =
        |key: &str| words[words.iter().position(|word| *word == key).unwrap() + 1].to_string();
    (after("port").parse().unwrap(), after("token"))
}

fn every_path_under(root: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path.clone());
            }
            paths.push(path);
        }
    }
    paths.sort();
    paths
}

#[test]
fn pair_prints_the_address_the_server_accepts() {
    let home = TempDir::new().unwrap();
    add_profile(home.path(), "main", &home.path().join("main-decks"));
    let (_server, served) = start_local_profile(home.path(), "main");
    set_profile_port(home.path(), "main", served.port);

    let out = raw_alix_env(&["profile", "pair", "main"], home.path(), &[]);

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let text = stdout(&out);
    let (port, token) = paired_port_and_token(&text);
    assert_eq!(served.port, port, "{text}");
    assert_eq!(
        "HTTP/1.1 200",
        version_status(port, Some(&token), "/api/version"),
        "the printed token on the printed port: {text}"
    );
    assert!(
        text.contains(&format!(":{port}/?token={token}")),
        "the tokened address: {text}"
    );
    assert!(!text.contains("not running"), "{text}");
}

#[test]
fn pair_on_a_stopped_profile_says_it_is_not_running() {
    let home = TempDir::new().unwrap();
    add_profile(home.path(), "main", &home.path().join("main-decks"));
    let token = "0123456789abcdef0123456789abcdef";
    write_token_file(home.path(), "main", token);
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    set_profile_port(home.path(), "main", free.local_addr().unwrap().port());
    drop(free);

    let out = raw_alix_env(&["profile", "pair", "main"], home.path(), &[]);

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let text = stdout(&out);
    assert_eq!(token, paired_port_and_token(&text).1, "{text}");
    assert!(
        text.contains("profile `main` is not running; start it with `alix profile main`"),
        "{text}"
    );
}

#[test]
fn pair_on_a_profile_never_started_fails_and_mints_nothing() {
    let home = TempDir::new().unwrap();
    add_profile(home.path(), "main", &home.path().join("main-decks"));
    let before = every_path_under(home.path());

    let out = raw_alix_env(&["profile", "pair", "main"], home.path(), &[]);

    assert!(!out.status.success(), "stdout: {}", stdout(&out));
    assert!(
        stderr(&out).contains("profile `main` has no token yet; start it once"),
        "{}",
        stderr(&out)
    );
    assert_eq!(before, every_path_under(home.path()), "pair created a path");
}

#[test]
fn pair_is_a_reserved_profile_name() {
    let home = TempDir::new().unwrap();
    let decks = home.path().join("decks");

    let out = raw_alix_env(
        &[
            "profile",
            "add",
            "pair",
            "--decks-root",
            decks.to_str().unwrap(),
        ],
        home.path(),
        &[],
    );

    assert!(!out.status.success(), "stdout: {}", stdout(&out));
    assert!(
        stderr(&out).contains("`pair` is a reserved profile command"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn pair_without_a_name_is_a_parser_error() {
    let home = TempDir::new().unwrap();

    let out = raw_alix_env(&["profile", "pair"], home.path(), &[]);

    assert_eq!(Some(2), out.status.code(), "stderr: {}", stderr(&out));
    assert!(
        stderr(&out).contains("required arguments were not provided"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn removed_forms_fail_in_the_parser_without_a_hint() {
    let home = TempDir::new().unwrap();
    let folder = home.path().join("folder");
    std::fs::create_dir(&folder).unwrap();
    let rows = vec![
        vec![folder.to_string_lossy().into_owned()],
        vec!["--config".to_string(), "old.toml".to_string()],
        vec![
            "stats".to_string(),
            "x.md".to_string(),
            "--config".to_string(),
            "old.toml".to_string(),
        ],
        vec!["--lan".to_string()],
        vec![
            "profile".to_string(),
            "add".to_string(),
            "x".to_string(),
            "--adult".to_string(),
        ],
    ];
    for row in rows {
        let args = row.iter().map(String::as_str).collect::<Vec<_>>();
        let out = raw_alix_env(&args, home.path(), &[]);
        assert!(!out.status.success(), "accepted removed form {row:?}");
        assert_eq!(Some(2), out.status.code(), "{row:?}: {}", stderr(&out));
        assert!(
            stderr(&out).contains("Usage:")
                || stderr(&out).contains("unexpected argument")
                || stderr(&out).contains("unrecognized subcommand"),
            "removed form {row:?} did not get clap's own error: {}",
            stderr(&out)
        );
        assert!(
            !stderr(&out).contains("did you mean"),
            "removed form {row:?} got a hint: {}",
            stderr(&out)
        );
    }
}

#[test]
fn no_profile_and_no_terminal_names_profile_add_and_creates_nothing() {
    let home = TempDir::new().unwrap();
    for args in [vec![], vec!["config"], vec!["deck", "generate", "topic"]] {
        let out = raw_alix_env(&args, home.path(), &[]);
        assert!(!out.status.success(), "{args:?}: {}", stderr(&out));
        assert!(
            stderr(&out).contains("no profile yet; create one with `alix profile add`"),
            "{args:?}: {}",
            stderr(&out)
        );
    }

    let add = raw_alix_env(&["profile", "add"], home.path(), &[]);
    assert!(!add.status.success());
    assert!(
        stderr(&add).contains("a name and `--decks-root` are required"),
        "{}",
        stderr(&add)
    );

    for args in [
        &["profile", "missing"][..],
        &["config", "--profile", "missing"][..],
    ] {
        let out = raw_alix_env(args, home.path(), &[]);
        assert!(!out.status.success(), "{args:?}");
        assert!(
            stderr(&out).contains("no profile `missing`"),
            "{args:?}: {}",
            stderr(&out)
        );
    }
    assert!(!test_config_dir(home.path()).join("profiles").exists());

    let outside = TempDir::new().unwrap();
    let deck = write(outside.path(), "outside.md", VALID_DECK);
    let doctor = raw_alix_env(&["doctor", &deck], home.path(), &[]);
    assert!(doctor.status.success(), "stderr: {}", stderr(&doctor));
    assert!(!test_config_dir(home.path()).join("profiles").exists());
}

#[test]
fn law_a_path_no_profile_owns_is_refused_and_nothing_is_written() {
    let home = TempDir::new().unwrap();
    let owned = home.path().join("owned");
    let owned_workspace = owned.join("workspace");
    std::fs::create_dir_all(owned_workspace.join("decks")).unwrap();
    std::fs::write(owned_workspace.join("alix.toml"), "").unwrap();
    add_profile(home.path(), "main", &owned);

    let outside = TempDir::new().unwrap();
    let workspace = outside.path().join("workspace");
    std::fs::create_dir_all(workspace.join("decks")).unwrap();
    std::fs::write(workspace.join("alix.toml"), "").unwrap();
    let deck = write(&workspace.join("decks"), "d.md", VALID_DECK);
    let trace = write(
        outside.path(),
        "trace.md",
        "---\ntrace: source.txt\n---\n## q\na\n",
    );
    let tsv = write(outside.path(), "cards.tsv", "front\tback\n");
    let archive = write(outside.path(), "received.zip", "not a zip\n");
    let source = write(outside.path(), "source.txt", "source\n");
    let fresh = outside.path().join("fresh-workspace");
    let owned_movable = write(&owned_workspace.join("decks"), "owned.md", VALID_DECK);
    let working = TempDir::new().unwrap();

    let rows = vec![
        ("stats", vec!["stats".into(), deck.clone()]),
        ("list", vec!["list".into(), deck.clone()]),
        ("reset", vec!["reset".into(), deck.clone(), "--yes".into()]),
        (
            "doctor folder",
            vec!["doctor".into(), workspace.display().to_string()],
        ),
        (
            "doctor folder repair",
            vec![
                "doctor".into(),
                workspace.display().to_string(),
                "--repair-cite-locators".into(),
            ],
        ),
        (
            "deck init",
            vec!["deck".into(), "init".into(), deck.clone()],
        ),
        (
            "deck augment",
            vec![
                "deck".into(),
                "augment".into(),
                deck.clone(),
                "--target".into(),
                "choices".into(),
            ],
        ),
        (
            "deck copy source",
            vec![
                "deck".into(),
                "copy".into(),
                deck.clone(),
                owned_workspace.display().to_string(),
            ],
        ),
        (
            "deck move source",
            vec![
                "deck".into(),
                "move".into(),
                deck.clone(),
                owned_workspace.display().to_string(),
                "--yes".into(),
            ],
        ),
        (
            "deck copy destination",
            vec![
                "deck".into(),
                "copy".into(),
                owned_movable.clone(),
                workspace.display().to_string(),
            ],
        ),
        (
            "deck move destination",
            vec![
                "deck".into(),
                "move".into(),
                owned_movable.clone(),
                workspace.display().to_string(),
                "--yes".into(),
            ],
        ),
        (
            "deck remove",
            vec!["deck".into(), "remove".into(), deck.clone(), "--yes".into()],
        ),
        (
            "deck restore",
            vec!["deck".into(), "restore".into(), deck.clone()],
        ),
        (
            "deck source",
            vec!["deck".into(), "source".into(), "list".into(), deck.clone()],
        ),
        (
            "deck source add",
            vec![
                "deck".into(),
                "source".into(),
                "add".into(),
                deck.clone(),
                source.clone(),
            ],
        ),
        (
            "deck source remove",
            vec![
                "deck".into(),
                "source".into(),
                "remove".into(),
                deck.clone(),
                "source-dead".into(),
            ],
        ),
        (
            "deck source update",
            vec![
                "deck".into(),
                "source".into(),
                "update".into(),
                deck.clone(),
                "source-dead".into(),
                source.clone(),
            ],
        ),
        (
            "deck source bind",
            vec![
                "deck".into(),
                "source".into(),
                "bind".into(),
                deck.clone(),
                "source-dead".into(),
                "topic-dead".into(),
            ],
        ),
        (
            "deck source unbind",
            vec![
                "deck".into(),
                "source".into(),
                "unbind".into(),
                deck.clone(),
                "source-dead".into(),
                "topic-dead".into(),
            ],
        ),
        (
            "deck source root set",
            vec![
                "deck".into(),
                "source".into(),
                "root".into(),
                "set".into(),
                deck.clone(),
                "src".into(),
                ".".into(),
            ],
        ),
        (
            "deck source root unset",
            vec![
                "deck".into(),
                "source".into(),
                "root".into(),
                "unset".into(),
                deck.clone(),
                "src".into(),
            ],
        ),
        (
            "trace rebuild",
            vec!["deck".into(), "generate".into(), trace],
        ),
        (
            "deck generate into",
            vec![
                "deck".into(),
                "generate".into(),
                source.clone(),
                "--into".into(),
                workspace.display().to_string(),
            ],
        ),
        (
            "deck generate trace into",
            vec![
                "deck".into(),
                "generate".into(),
                source.clone(),
                "--trace".into(),
                "--into".into(),
                workspace.display().to_string(),
            ],
        ),
        (
            "deck import workspace",
            vec![
                "deck".into(),
                "import".into(),
                tsv.clone(),
                "--workspace".into(),
                workspace.display().to_string(),
            ],
        ),
        (
            "workspace generate into",
            vec![
                "workspace".into(),
                "generate".into(),
                outside.path().display().to_string(),
                "--into".into(),
                workspace.display().to_string(),
            ],
        ),
        (
            "workspace init",
            vec![
                "workspace".into(),
                "init".into(),
                fresh.display().to_string(),
            ],
        ),
        (
            "workspace update",
            vec![
                "workspace".into(),
                "update".into(),
                workspace.display().to_string(),
            ],
        ),
        (
            "workspace update apply",
            vec![
                "workspace".into(),
                "update".into(),
                workspace.display().to_string(),
                "--apply".into(),
            ],
        ),
        (
            "workspace update discard",
            vec![
                "workspace".into(),
                "update".into(),
                workspace.display().to_string(),
                "--discard".into(),
            ],
        ),
        (
            "workspace augment",
            vec![
                "workspace".into(),
                "augment".into(),
                workspace.display().to_string(),
                "--target".into(),
                "choices".into(),
            ],
        ),
        (
            "workspace deadline",
            vec![
                "workspace".into(),
                "deadline".into(),
                workspace.display().to_string(),
                "2030-01-01".into(),
            ],
        ),
        ("share", vec!["share".into(), deck.clone(), "--zip".into()]),
        (
            "receive workspace",
            vec![
                "receive".into(),
                archive,
                "--workspace".into(),
                workspace.display().to_string(),
            ],
        ),
        (
            "reset orphans",
            vec![
                "reset".into(),
                "--orphans".into(),
                workspace.display().to_string(),
                "--yes".into(),
            ],
        ),
    ];

    let before_outside = tree_bytes(outside.path());
    let before_owned = tree_bytes(&owned);
    let before_config = tree_bytes(&test_config_dir(home.path()));
    let before_working = tree_bytes(working.path());
    for (name, args) in rows {
        let args = args.iter().map(String::as_str).collect::<Vec<_>>();
        let out = alix_in(working.path(), home.path(), &args);
        assert!(!out.status.success(), "{name} accepted an unowned path");
        assert!(
            stderr(&out).contains("is not inside any profile's decks root"),
            "{name}: {}",
            stderr(&out)
        );
        assert_eq!(
            before_outside,
            tree_bytes(outside.path()),
            "{name} wrote outside its profile"
        );
        assert_eq!(
            before_owned,
            tree_bytes(&owned),
            "{name} wrote in the profile"
        );
        assert_eq!(
            before_config,
            tree_bytes(&test_config_dir(home.path())),
            "{name} changed the config folder"
        );
        assert_eq!(
            before_working,
            tree_bytes(working.path()),
            "{name} wrote in the working folder"
        );
    }
    assert!(Path::new(&owned_movable).is_file());

    let trace_out = alix_in(
        outside.path(),
        home.path(),
        &["deck", "generate", &source, "--trace"],
    );
    assert!(!trace_out.status.success());
    assert!(
        stderr(&trace_out).contains("is not inside any profile's decks root"),
        "{}",
        stderr(&trace_out)
    );

    let imported = raw_alix_env(
        &["deck", "import", &tsv, "--output", "outside-cards"],
        home.path(),
        &[],
    );
    assert!(imported.status.success(), "{}", stderr(&imported));
    assert!(owned.join("outside-cards.md").is_file());

    let archive_deck = write(outside.path(), "archive-deck.md", VALID_DECK);
    let accepted_archive = outside.path().join("archive-deck.zip");
    alix::share::zip_to(Path::new(&archive_deck), &accepted_archive).unwrap();
    let received = raw_alix_env(
        &["receive", accepted_archive.to_str().unwrap()],
        home.path(),
        &[],
    );
    assert!(received.status.success(), "{}", stderr(&received));
    assert!(owned.join("archive-deck.md").is_file());

    let reports = home.path().join("reports");
    let report = raw_alix_env(
        &[
            "bug-report",
            "--out",
            reports.to_str().unwrap(),
            "--include-deck",
            &deck,
        ],
        home.path(),
        &[],
    );
    assert!(report.status.success(), "{}", stderr(&report));
}

#[test]
fn deck_source_by_id_from_an_unowned_folder_uses_the_default_profile() {
    let home = TempDir::new().unwrap();
    let root = home.path().join("root");
    let outside = home.path().join("outside");
    std::fs::create_dir_all(root.join("workspace/decks")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(root.join("workspace/alix.toml"), "").unwrap();
    std::fs::write(
        root.join("workspace/decks/d.md"),
        "---\nid: deck-defaultsource\n---\n## q\na\n",
    )
    .unwrap();
    add_profile(home.path(), "main", &root);

    let out = alix_in(
        &outside,
        home.path(),
        &["deck", "source", "list", "deck-defaultsource"],
    );

    assert!(out.status.success(), "{}", stderr(&out));
}

#[test]
fn law_every_profile_flag_command_selects_the_requested_or_default_profile() {
    let home = TempDir::new().unwrap();
    let x_root = home.path().join("x-root");
    let y_root = home.path().join("y-root");
    add_profile(home.path(), "x", &x_root);
    add_profile(home.path(), "y", &y_root);
    let profiles = test_config_dir(home.path()).join("profiles");
    std::fs::write(profiles.join("default"), "y\n").unwrap();
    std::fs::write(
        profiles.join("x.toml"),
        format!("decks_root = {:?}\nprofile_marker_x = true\n", x_root),
    )
    .unwrap();
    std::fs::write(
        profiles.join("y.toml"),
        format!("decks_root = {:?}\nprofile_marker_y = true\n", y_root),
    )
    .unwrap();
    let source = home.path().join("source");
    std::fs::create_dir_all(&source).unwrap();
    let tsv = write(home.path(), "cards.tsv", "front\tback\n");

    let rows = vec![
        (
            vec!["reset", "--all", "--profile", "x"],
            vec!["reset", "--all"],
        ),
        (
            vec!["deck", "generate", "input", "--profile", "x"],
            vec!["deck", "generate", "input"],
        ),
        (
            vec!["deck", "import", &tsv, "--profile", "x"],
            vec!["deck", "import", &tsv],
        ),
        (
            vec![
                "workspace",
                "generate",
                source.to_str().unwrap(),
                "--profile",
                "x",
            ],
            vec!["workspace", "generate", source.to_str().unwrap()],
        ),
        (
            vec!["receive", "missing.zip", "--profile", "x"],
            vec!["receive", "missing.zip"],
        ),
        (vec!["bug-report", "--profile", "x"], vec!["bug-report"]),
        (vec!["config", "--profile", "x"], vec!["config"]),
    ];

    for (flagged, defaulted) in rows {
        for (args, expected) in [(flagged, "x.toml"), (defaulted, "y.toml")] {
            let out = raw_alix_env(&args, home.path(), &[]);
            assert!(
                !out.status.success(),
                "{args:?} ignored its invalid profile"
            );
            assert!(
                stderr(&out).contains(expected),
                "{args:?} did not select {expected}: {}",
                stderr(&out)
            );
        }
    }

    for (args, expected) in [
        (vec!["doctor", "--profile", "x"], "x.toml"),
        (vec!["doctor"], "y.toml"),
    ] {
        let out = raw_alix_env(&args, home.path(), &[]);
        let text = format!("{}{}", stdout(&out), stderr(&out));
        assert!(
            text.contains(expected),
            "{args:?} did not diagnose {expected}: {text}"
        );
    }

    let source_home = TempDir::new().unwrap();
    let x_root = source_home.path().join("x-root");
    let y_root = source_home.path().join("y-root");
    for (name, root, id) in [
        ("x", &x_root, "deck-profilex"),
        ("y", &y_root, "deck-profiley"),
    ] {
        std::fs::create_dir_all(root.join("workspace/decks")).unwrap();
        std::fs::write(root.join("workspace/alix.toml"), "").unwrap();
        std::fs::write(
            root.join("workspace/decks/d.md"),
            format!("---\nid: {id}\n---\n## q\na\n"),
        )
        .unwrap();
        add_profile(source_home.path(), name, root);
    }
    std::fs::write(
        test_config_dir(source_home.path()).join("profiles/default"),
        "y\n",
    )
    .unwrap();
    let source_x = write(source_home.path(), "source-x.txt", "source x\n");
    let source_y = write(source_home.path(), "source-y.txt", "source y\n");
    let source_root = format!("src={}", source_home.path().display());
    for (cwd, args, copy, other) in [
        (
            &x_root,
            vec![
                "deck",
                "source",
                "add",
                "deck-profilex",
                &source_x,
                "--root",
                &source_root,
                "--profile",
                "x",
            ],
            x_root
                .join("workspace/sources/deck-profilex")
                .join(format!("{}.txt", alix::sources::source_id(b"source x\n"))),
            y_root
                .join("workspace/sources/deck-profilex")
                .join(format!("{}.txt", alix::sources::source_id(b"source x\n"))),
        ),
        (
            &y_root,
            vec![
                "deck",
                "source",
                "add",
                "deck-profiley",
                &source_y,
                "--root",
                &source_root,
            ],
            y_root
                .join("workspace/sources/deck-profiley")
                .join(format!("{}.txt", alix::sources::source_id(b"source y\n"))),
            x_root
                .join("workspace/sources/deck-profiley")
                .join(format!("{}.txt", alix::sources::source_id(b"source y\n"))),
        ),
    ] {
        let out = alix_in(cwd, source_home.path(), &args);
        assert!(out.status.success(), "{args:?}: {}", stderr(&out));
        assert!(copy.is_file(), "{args:?}: no {}", copy.display());
        assert!(!other.exists(), "{args:?}: wrote {}", other.display());
    }

    let x_deck = x_root.join("workspace/decks/d.md");
    let wrong_owner = raw_alix_env(
        &[
            "deck",
            "source",
            "list",
            x_deck.to_str().unwrap(),
            "--profile",
            "y",
        ],
        source_home.path(),
        &[],
    );
    assert!(!wrong_owner.status.success());
    assert!(
        stderr(&wrong_owner).contains("belongs to profile `x`"),
        "{}",
        stderr(&wrong_owner)
    );

    let x_workspace = x_root.join("workspace");
    let x_path_deck = x_workspace.join("decks/d.md");
    let source = write(source_home.path(), "outside-source.txt", "source\n");
    let tsv = write(source_home.path(), "outside.tsv", "front\tback\n");
    let archive_source = write(
        source_home.path(),
        "received.md",
        &VALID_DECK.replace("deck-mathdeck", "deck-wrongowner"),
    );
    let archive = source_home.path().join("received.zip");
    alix::share::zip_to(Path::new(&archive_source), &archive).unwrap();
    let wrong_owner_rows = [
        vec![
            "reset".to_string(),
            x_path_deck.display().to_string(),
            "--yes".to_string(),
            "--profile".to_string(),
            "y".to_string(),
        ],
        vec![
            "deck".to_string(),
            "generate".to_string(),
            source.clone(),
            "--into".to_string(),
            x_workspace.display().to_string(),
            "--profile".to_string(),
            "y".to_string(),
        ],
        vec![
            "deck".to_string(),
            "import".to_string(),
            tsv,
            "--workspace".to_string(),
            x_workspace.display().to_string(),
            "--profile".to_string(),
            "y".to_string(),
        ],
        vec![
            "workspace".to_string(),
            "generate".to_string(),
            source,
            "--into".to_string(),
            x_workspace.display().to_string(),
            "--profile".to_string(),
            "y".to_string(),
        ],
        vec![
            "receive".to_string(),
            archive.display().to_string(),
            "--workspace".to_string(),
            x_workspace.display().to_string(),
            "--profile".to_string(),
            "y".to_string(),
        ],
        vec![
            "doctor".to_string(),
            x_workspace.display().to_string(),
            "--profile".to_string(),
            "y".to_string(),
        ],
    ];
    for args in wrong_owner_rows {
        let args = args.iter().map(String::as_str).collect::<Vec<_>>();
        let out = raw_alix_env(&args, source_home.path(), &[]);
        assert!(!out.status.success(), "{args:?}");
        assert!(
            stderr(&out).contains("belongs to profile `x`"),
            "{args:?}: {}",
            stderr(&out)
        );
    }

    std::fs::remove_file(
        test_config_dir(source_home.path())
            .join("profiles")
            .join("default"),
    )
    .unwrap();
    let no_default = raw_alix_env(&["config"], source_home.path(), &[]);
    assert!(!no_default.status.success());
    assert_eq!(
        "Error: no default profile; set one with `alix profile default <name>`\n",
        stderr(&no_default)
    );
}

#[test]
fn law_every_profile_flag_command_changes_only_requested_or_default_profile() {
    use std::os::unix::fs::PermissionsExt;

    let home = TempDir::new().unwrap();
    let x_root = home.path().join("x-root");
    let y_root = home.path().join("y-root");
    let source_x = home.path().join("outside-source-x");
    let source_y = home.path().join("outside-source-y");
    for source in [&source_x, &source_y] {
        std::fs::create_dir_all(source).unwrap();
        write(source, "notes.md", "source material\n");
    }

    let request = home.path().join("request.txt");
    let plan = write(
        home.path(),
        "plan.txt",
        "1. [deck] The facts\n   requires: none\n",
    );
    let generated = write(
        home.path(),
        "generated.txt",
        "## Generated Q\nGenerated A\n",
    );
    let backend = home.path().join("fake-claude");
    std::fs::write(
        &backend,
        format!(
            "#!/bin/sh\ncat > {request}\nif grep -q 'Output a PLAN' {request}; then cat {plan}; else cat {generated}; fi\n",
            request = request.display(),
            plan = plan,
            generated = generated,
        ),
    )
    .unwrap();
    std::fs::set_permissions(&backend, std::fs::Permissions::from_mode(0o755)).unwrap();
    let settings = format!(
        "[ask]\ncommand = \"{}\"\ntimeout_secs = 10\n",
        backend.display()
    );
    install_profile_fixture(home.path(), "x", &x_root, &settings);
    install_profile_fixture(home.path(), "y", &y_root, &settings);
    std::fs::write(test_config_dir(home.path()).join("profiles/default"), "y\n").unwrap();

    for (args, name, root) in [
        (vec!["config", "--profile", "x"], "x", &x_root),
        (vec!["config"], "y", &y_root),
    ] {
        let out = raw_alix_env(&args, home.path(), &[]);
        assert!(out.status.success(), "{args:?}: {}", stderr(&out));
        assert!(
            stdout(&out).contains(&format!("profile: {name}"))
                && stdout(&out).contains(root.to_str().unwrap()),
            "{args:?}: {}",
            stdout(&out)
        );
    }

    for (args, root) in [
        (vec!["doctor", "--profile", "x"], &x_root),
        (vec!["doctor"], &y_root),
    ] {
        let out = raw_alix_env(&args, home.path(), &[]);
        assert!(out.status.success(), "{args:?}: {}", stderr(&out));
        let text = format!("{}{}", stdout(&out), stderr(&out));
        assert!(text.contains(root.to_str().unwrap()), "{args:?}: {text}");
    }

    let tsv = write(home.path(), "outside.tsv", "front\tback\n");
    for (args, target, other) in [
        (
            vec![
                "deck",
                "import",
                &tsv,
                "--output",
                "flagged",
                "--profile",
                "x",
            ],
            x_root.join("flagged.md"),
            y_root.join("flagged.md"),
        ),
        (
            vec!["deck", "import", &tsv, "--output", "defaulted"],
            y_root.join("defaulted.md"),
            x_root.join("defaulted.md"),
        ),
    ] {
        let out = raw_alix_env(&args, home.path(), &[]);
        assert!(out.status.success(), "{args:?}: {}", stderr(&out));
        assert!(target.is_file() && !other.exists(), "{args:?}");
    }

    for (args, target, other) in [
        (
            vec![
                "deck",
                "generate",
                "https://example.test/x",
                "--output",
                "flagged-generated",
                "--profile",
                "x",
            ],
            x_root.join("flagged-generated.md"),
            y_root.join("flagged-generated.md"),
        ),
        (
            vec![
                "deck",
                "generate",
                "https://example.test/y",
                "--output",
                "default-generated",
            ],
            y_root.join("default-generated.md"),
            x_root.join("default-generated.md"),
        ),
    ] {
        let out = raw_alix_env(&args, home.path(), &[]);
        assert!(out.status.success(), "{args:?}: {}", stderr(&out));
        assert!(target.is_file() && !other.exists(), "{args:?}");
    }

    for (args, target, other) in [
        (
            vec![
                "workspace",
                "generate",
                source_x.to_str().unwrap(),
                "--profile",
                "x",
                "--yes",
            ],
            x_root.join("outside-source-x/alix.toml"),
            y_root.join("outside-source-x/alix.toml"),
        ),
        (
            vec!["workspace", "generate", source_y.to_str().unwrap(), "--yes"],
            y_root.join("outside-source-y/alix.toml"),
            x_root.join("outside-source-y/alix.toml"),
        ),
    ] {
        let out = raw_alix_env(&args, home.path(), &[]);
        assert!(out.status.success(), "{args:?}: {}", stderr(&out));
        assert!(target.is_file(), "{args:?}: no {}", target.display());
        assert!(!other.exists(), "{args:?}: wrote {}", other.display());
    }

    let archive_source_x = write(home.path(), "received-x.md", VALID_DECK);
    let archive_source_y = write(
        home.path(),
        "received-y.md",
        &VALID_DECK.replace("deck-mathdeck", "deck-received-y"),
    );
    let archive_x = home.path().join("received-x.zip");
    let archive_y = home.path().join("received-y.zip");
    alix::share::zip_to(Path::new(&archive_source_x), &archive_x).unwrap();
    alix::share::zip_to(Path::new(&archive_source_y), &archive_y).unwrap();
    for (args, target, other) in [
        (
            vec!["receive", archive_x.to_str().unwrap(), "--profile", "x"],
            x_root.join("received-x.md"),
            y_root.join("received-x.md"),
        ),
        (
            vec!["receive", archive_y.to_str().unwrap()],
            y_root.join("received-y.md"),
            x_root.join("received-y.md"),
        ),
    ] {
        let out = raw_alix_env(&args, home.path(), &[]);
        assert!(out.status.success(), "{args:?}: {}", stderr(&out));
        assert!(target.is_file() && !other.exists(), "{args:?}");
    }

    for (args, report_dir, selected, rejected) in [
        (
            vec!["bug-report", "--profile", "x"],
            home.path().join("reports-x"),
            "x-root",
            "y-root",
        ),
        (
            vec!["bug-report"],
            home.path().join("reports-y"),
            "y-root",
            "x-root",
        ),
    ] {
        let mut args = args;
        args.extend(["--out", report_dir.to_str().unwrap()]);
        let out = raw_alix_env(&args, home.path(), &[]);
        assert!(out.status.success(), "{args:?}: {}", stderr(&out));
        let archive = std::fs::read_dir(&report_dir)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let mut zip = zip::ZipArchive::new(std::fs::File::open(archive).unwrap()).unwrap();
        let mut profile_config = String::new();
        std::io::Read::read_to_string(
            &mut zip.by_name("config.profile.toml").unwrap(),
            &mut profile_config,
        )
        .unwrap();
        assert!(
            profile_config.contains(selected),
            "{args:?}: the report's profile file is not the one rooted at {selected}: {profile_config}"
        );
        assert!(
            !profile_config.contains(rejected),
            "{args:?}: the report's profile file names {rejected}: {profile_config}"
        );
        assert!(
            !(0..zip.len()).any(|index| zip
                .by_index(index)
                .unwrap()
                .name()
                .unwrap()
                .starts_with("profiles/")),
            "{args:?}: a profile's name is in the file list"
        );
    }

    let x_deck = write(&x_root, "reset-x.md", VALID_DECK);
    let y_deck = write(
        &y_root,
        "reset-y.md",
        &VALID_DECK.replace("deck-mathdeck", "deck-profiley"),
    );
    for deck in [&x_deck, &y_deck] {
        let parsed =
            alix::parser::parse_str(deck, &std::fs::read_to_string(deck).unwrap()).unwrap();
        let mut store = decks_store(&[deck]);
        store.get_or_insert(&parsed[0].id().unwrap());
        store.save().unwrap();
    }
    let flagged = raw_alix_env(
        &["reset", "--all", "--yes", "--profile", "x"],
        home.path(),
        &[],
    );
    assert!(flagged.status.success(), "{}", stderr(&flagged));
    assert_eq!(0, decks_store(&[&x_deck]).len());
    assert_eq!(1, decks_store(&[&y_deck]).len());
    let parsed =
        alix::parser::parse_str(&x_deck, &std::fs::read_to_string(&x_deck).unwrap()).unwrap();
    let mut x_store = decks_store(&[&x_deck]);
    x_store.get_or_insert(&parsed[0].id().unwrap());
    x_store.save().unwrap();
    let defaulted = raw_alix_env(&["reset", "--all", "--yes"], home.path(), &[]);
    assert!(defaulted.status.success(), "{}", stderr(&defaulted));
    assert_eq!(1, decks_store(&[&x_deck]).len());
    assert_eq!(0, decks_store(&[&y_deck]).len());
}

#[test]
fn a_profile_file_that_does_not_load_fails_a_path_command() {
    let home = TempDir::new().unwrap();
    let main_root = home.path().join("main-root");
    let other_root = home.path().join("other-root");
    add_profile(home.path(), "main", &main_root);
    add_profile(home.path(), "other", &other_root);
    let deck = write(&main_root, "d.md", VALID_DECK);
    let other_file = test_config_dir(home.path()).join("profiles/other.toml");
    std::fs::write(
        &other_file,
        format!("decks_root = {:?}\n", other_root.join("link/../decks")),
    )
    .unwrap();

    let extra_root = home.path().join("extra-root");
    for args in [
        vec!["stats", &deck],
        vec!["profile", "list"],
        vec![
            "profile",
            "add",
            "extra",
            "--decks-root",
            extra_root.to_str().unwrap(),
        ],
    ] {
        let out = raw_alix_env(&args, home.path(), &[]);
        assert!(!out.status.success(), "{args:?}");
        assert!(
            stderr(&out).contains(other_file.to_str().unwrap())
                && stderr(&out).contains("profile `other`")
                && stderr(&out).contains("a decks root cannot contain `..`"),
            "{args:?}: {}",
            stderr(&out)
        );
    }

    let doctor = raw_alix_env(&["doctor"], home.path(), &[]);
    let doctor_text = format!("{}{}", stdout(&doctor), stderr(&doctor));
    assert!(!doctor.status.success(), "{doctor_text}");
    assert!(
        doctor_text.contains(other_file.to_str().unwrap())
            && doctor_text.contains("profile `other`")
            && doctor_text.contains("a decks root cannot contain `..`"),
        "{doctor_text}"
    );
}

#[test]
fn bare_doctor_with_an_invalid_default_root_names_no_placeholder() {
    let home = TempDir::new().unwrap();
    let root = home.path().join("root");
    add_profile(home.path(), "main", &root);
    let main_file = test_config_dir(home.path()).join("profiles/main.toml");
    std::fs::write(
        &main_file,
        format!("decks_root = {:?}\n", root.join("link/../decks")),
    )
    .unwrap();

    let doctor = raw_alix_env(&["doctor"], home.path(), &[]);
    let text = format!("{}{}", stdout(&doctor), stderr(&doctor));

    assert!(!doctor.status.success(), "{text}");
    assert!(
        text.contains(main_file.to_str().unwrap())
            && text.contains("a decks root cannot contain `..`"),
        "{text}"
    );
    assert!(!text.contains(".invalid-root"), "{text}");
}

#[cfg(unix)]
#[test]
fn law_a_deck_is_never_written_to_an_output_name_that_is_a_symbolic_link() {
    let home = TempDir::new().unwrap();
    let root = home.path().join("root");
    add_profile(home.path(), "main", &root);
    let tsv = write(home.path(), "cards.tsv", "Q1\tA1\n");
    let real = root.join("real.md");
    std::fs::write(&real, "## mine\nkept\n").unwrap();
    std::os::unix::fs::symlink(&real, root.join("linked.md")).unwrap();
    std::os::unix::fs::symlink(root.join("gone.md"), root.join("dangling.md")).unwrap();

    for (label, args) in [
        (
            "import onto a link to a deck, forced",
            vec![
                "deck",
                "import",
                tsv.as_str(),
                "--output",
                "linked",
                "--force",
            ],
        ),
        (
            "import onto a dangling link",
            vec!["deck", "import", tsv.as_str(), "--output", "dangling"],
        ),
        (
            "generate onto a link to a deck, forced",
            vec![
                "deck",
                "generate",
                tsv.as_str(),
                "--output",
                "linked",
                "--force",
                "--yes",
            ],
        ),
        (
            "generate onto a dangling link",
            vec![
                "deck",
                "generate",
                tsv.as_str(),
                "--output",
                "dangling",
                "--yes",
            ],
        ),
    ] {
        let out = raw_alix_env(&args, home.path(), &[("PATH", "")]);
        assert!(!out.status.success(), "{label}: the write was accepted");
        assert!(
            stderr(&out).contains("is a symbolic link"),
            "{label}: {}",
            stderr(&out)
        );
        assert_eq!(
            "## mine\nkept\n",
            std::fs::read_to_string(&real).unwrap(),
            "{label}: the linked deck changed"
        );
        assert!(
            !root.join("gone.md").exists(),
            "{label}: wrote through the dangling link"
        );
        for link in ["linked.md", "dangling.md"] {
            assert!(
                std::fs::symlink_metadata(root.join(link))
                    .unwrap()
                    .is_symlink(),
                "{label}: {link} is no longer a link"
            );
        }
    }
}

#[test]
fn law_workspace_generate_builds_only_into_a_missing_or_empty_folder() {
    const REFUSAL: &str = "a workspace is generated into a new or empty folder";
    let home = TempDir::new().unwrap();
    let root = home.path().join("root");
    add_profile(home.path(), "main", &root);
    let source = home.path().join("source");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(source.join("a.rs"), "fn main() {}\n").unwrap();

    type Files = &'static [(&'static str, &'static str)];
    let occupied: [(&str, &str, Files); 4] = [
        (
            "a folder holding a file",
            "notes",
            &[("notes/todo.txt", "mine")],
        ),
        (
            "a folder holding only a hidden file",
            "hidden",
            &[("hidden/.keep", "")],
        ),
        (
            "an existing workspace",
            "course",
            &[("course/alix.toml", ""), ("course/decks/d.md", "## q\na\n")],
        ),
        (
            "the default folder, named after the source",
            "source",
            &[("source/x", "mine")],
        ),
    ];
    for (label, target, files) in occupied {
        for (file, text) in files {
            let file = root.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let target = root.join(target);
        let mut args = vec!["workspace", "generate", source.to_str().unwrap(), "--yes"];
        if label != "the default folder, named after the source" {
            args.extend(["--into", target.to_str().unwrap()]);
        }
        let out = raw_alix_env(&args, home.path(), &[("PATH", "")]);
        assert!(!out.status.success(), "{label}: the build was accepted");
        assert!(
            stderr(&out).contains(REFUSAL) && stderr(&out).contains(target.to_str().unwrap()),
            "{label}: {}",
            stderr(&out)
        );
        assert!(
            !stderr(&out).contains("Exploring"),
            "{label}: refused only after the backend was asked: {}",
            stderr(&out)
        );
        for (file, text) in files {
            assert_eq!(
                *text,
                std::fs::read_to_string(root.join(file)).unwrap(),
                "{label}: {file} changed"
            );
        }
    }

    let file_target = root.join("plain.md");
    std::fs::write(&file_target, "mine").unwrap();
    let out = raw_alix_env(
        &[
            "workspace",
            "generate",
            source.to_str().unwrap(),
            "--into",
            file_target.to_str().unwrap(),
            "--yes",
        ],
        home.path(),
        &[("PATH", "")],
    );
    assert!(
        !out.status.success() && stderr(&out).contains(REFUSAL),
        "a file as the target: {}",
        stderr(&out)
    );

    let forced = raw_alix_env(
        &[
            "workspace",
            "generate",
            source.to_str().unwrap(),
            "--into",
            root.join("notes").to_str().unwrap(),
            "--yes",
            "--force",
        ],
        home.path(),
        &[("PATH", "")],
    );
    assert!(
        !forced.status.success() && stderr(&forced).contains("unexpected argument '--force'"),
        "`workspace generate` takes no --force: {}",
        stderr(&forced)
    );
}

#[test]
fn law_a_decks_root_is_never_itself_a_workspace() {
    const REFUSAL: &str = "a decks root cannot itself be a workspace";
    let home = TempDir::new().unwrap();
    let workspace = home.path().join("course");
    std::fs::create_dir_all(workspace.join("decks")).unwrap();
    std::fs::write(workspace.join("alix.toml"), "").unwrap();

    let add = raw_alix_env(
        &[
            "profile",
            "add",
            "w",
            "--decks-root",
            workspace.to_str().unwrap(),
        ],
        home.path(),
        &[],
    );
    assert!(!add.status.success(), "profile add accepted a workspace");
    assert!(stderr(&add).contains(REFUSAL), "{}", stderr(&add));
    assert!(
        !test_config_dir(home.path())
            .join("profiles/w.toml")
            .exists(),
        "a refused profile add wrote a profile file"
    );

    let root = home.path().join("root");
    add_profile(home.path(), "main", &root);
    let source = home.path().join("source");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(source.join("a.rs"), "fn main() {}\n").unwrap();
    for (label, args) in [
        (
            "workspace init",
            vec!["workspace", "init", root.to_str().unwrap()],
        ),
        (
            "workspace generate",
            vec![
                "workspace",
                "generate",
                source.to_str().unwrap(),
                "--into",
                root.to_str().unwrap(),
                "--yes",
            ],
        ),
    ] {
        let out = raw_alix_env(&args, home.path(), &[("PATH", "")]);
        assert!(!out.status.success(), "{label} accepted the decks root");
        assert!(
            stderr(&out).contains("a workspace is a folder below the decks root"),
            "{label}: {}",
            stderr(&out)
        );
        assert!(
            !root.join("alix.toml").exists(),
            "{label} made the decks root a workspace"
        );
    }

    std::fs::write(root.join("alix.toml"), "").unwrap();
    let main_file = test_config_dir(home.path()).join("profiles/main.toml");
    let config = raw_alix_env(&["config"], home.path(), &[]);
    assert!(!config.status.success(), "a workspace root loaded");
    assert!(
        stderr(&config).contains(REFUSAL) && stderr(&config).contains(main_file.to_str().unwrap()),
        "the refusal must name the profile file: {}",
        stderr(&config)
    );
    let doctor = raw_alix_env(&["doctor", "--normalize"], home.path(), &[]);
    let text = format!("{}{}", stdout(&doctor), stderr(&doctor));
    assert!(!doctor.status.success(), "{text}");
    assert!(
        text.contains(REFUSAL)
            && text
                .lines()
                .any(|line| line.starts_with("! decks    skipped: the decks root does not load")),
        "{text}"
    );
}

#[test]
fn law_bare_doctor_skips_every_check_whose_settings_did_not_load() {
    let line = |text: &str, start: &str| text.lines().any(|line| line.starts_with(start));
    for (label, profile_file, shared_file, broken, root_loads) in [
        (
            "a relative root in the profile file",
            "decks_root = \"decks\"\n".to_string(),
            None,
            "`decks_root` must be an absolute path",
            false,
        ),
        (
            "an unknown key in the shared file",
            String::new(),
            Some("nonsense = 1\n"),
            "unknown field `nonsense`",
            true,
        ),
        (
            "an unknown key in the profile file",
            "[ask]\nbogus = 1\n".to_string(),
            None,
            "unknown field `bogus`",
            true,
        ),
    ] {
        let home = TempDir::new().unwrap();
        let root = home.path().join("root");
        add_profile(home.path(), "main", &root);
        let config_dir = test_config_dir(home.path());
        let main_file = config_dir.join("profiles/main.toml");
        let profile_text = if profile_file.starts_with("decks_root") {
            profile_file
        } else {
            format!(
                "decks_root = {:?}\n{profile_file}",
                root.canonicalize().unwrap()
            )
        };
        std::fs::write(&main_file, profile_text).unwrap();
        if let Some(shared) = shared_file {
            std::fs::write(config_dir.join("config.toml"), shared).unwrap();
        }
        let crlf_deck = "---\r\ntitle: T\r\n---\r\n## q\r\na\r\n";
        let deck = root.join("crlf.md");
        std::fs::write(&deck, crlf_deck).unwrap();

        let doctor = raw_alix_env(&["doctor"], home.path(), &[]);
        let text = format!("{}{}", stdout(&doctor), stderr(&doctor));
        assert!(!doctor.status.success(), "{label}: {text}");
        assert!(line(&text, "✗ config"), "{label}: {text}");
        assert_eq!(
            1,
            text.matches(broken).count(),
            "{label}: the broken setting must be reported once: {text}"
        );
        assert!(
            text.contains("correct that file and run `alix doctor` again")
                && !text.contains("fix or remove the offending key"),
            "{label}: {text}"
        );
        assert!(
            line(&text, "! backend  skipped: the profile does not load")
                && !line(&text, "✓ backend")
                && !line(&text, "✗ backend"),
            "{label}: the backend check must not run on stand-in settings: {text}"
        );
        assert_eq!(
            !root_loads,
            line(&text, "! decks    skipped: the decks root does not load"),
            "{label}: {text}"
        );
        assert_eq!(
            root_loads,
            text.lines()
                .any(|line| line.contains(" decks ") && line.contains("folders/workspaces")),
            "{label}: the decks check runs exactly when the root loads: {text}"
        );
        assert!(
            text.lines().any(|line| line.contains(" share ")),
            "{label}: a check that reads no setting must still run: {text}"
        );

        let flags = raw_alix_env(
            &[
                "doctor",
                "--grading",
                "--backends",
                "--repair-sources",
                "--normalize",
            ],
            home.path(),
            &[("PATH", "")],
        );
        let text = format!("{}{}", stdout(&flags), stderr(&flags));
        for skipped in [
            "! grading  skipped: the profile does not load",
            "! backends skipped: the profile does not load",
        ] {
            assert!(line(&text, skipped), "{label}: missing `{skipped}`: {text}");
        }
        assert!(
            !text.contains("grading spot-check:"),
            "{label}: no model call may be made on stand-in settings: {text}"
        );
        assert_eq!(
            root_loads,
            line(&text, "! sources  skipped: the profile does not load"),
            "{label}: {text}"
        );
        assert_eq!(
            root_loads,
            std::fs::read_to_string(&deck).unwrap() != crlf_deck,
            "{label}: a repair that reads no setting runs exactly when the root loads: {text}"
        );
    }
}

#[test]
fn doctor_touches_no_folder_for_a_profile_whose_root_does_not_load() {
    let home = TempDir::new().unwrap();
    let root = home.path().join("root");
    add_profile(home.path(), "main", &root);
    let main_file = test_config_dir(home.path()).join("profiles/main.toml");
    let cwd = home.path().join("elsewhere");
    std::fs::create_dir_all(cwd.join("sub")).unwrap();
    let crlf_deck = "---\r\ntitle: T\r\n---\r\n## q\r\na\r\n";
    let through_parent = format!("{}/sub/../through-parent", cwd.display());

    for (written_root, local) in [
        ("decks", cwd.join("decks")),
        ("~bob/decks", cwd.join("~bob/decks")),
        (through_parent.as_str(), cwd.join("through-parent")),
    ] {
        std::fs::write(&main_file, format!("decks_root = {written_root:?}\n")).unwrap();
        std::fs::create_dir_all(&local).unwrap();
        let deck = local.join("d.md");
        std::fs::write(&deck, crlf_deck).unwrap();
        let backup = local.join("d.md.bak");
        std::fs::write(&backup, "kept").unwrap();

        let out = alix_in(
            &cwd,
            home.path(),
            &["doctor", "--normalize", "--remove-backup-files", "--yes"],
        );
        let text = format!("{}{}", stdout(&out), stderr(&out));

        assert!(!out.status.success(), "{written_root:?}: {text}");
        assert!(
            text.contains(main_file.to_str().unwrap()),
            "{written_root:?}: {text}"
        );
        assert_eq!(
            crlf_deck,
            std::fs::read_to_string(&deck).unwrap(),
            "{written_root:?}: {text}"
        );
        assert!(backup.exists(), "{written_root:?}: {text}");
        assert!(!local.join(".alix").exists(), "{written_root:?}: {text}");
        assert!(
            text.contains("! decks    skipped: the decks root does not load"),
            "{written_root:?}: {text}"
        );
        for line in [
            "✓ store",
            "! store",
            "✗ store",
            "✓ decks",
            "✗ decks",
            "d.md",
        ] {
            assert!(!text.contains(line), "{written_root:?} {line:?}: {text}");
        }
    }
}

#[test]
fn a_relative_or_missing_decks_root_fails_naming_the_file() {
    let home = TempDir::new().unwrap();
    let root = home.path().join("root");
    add_profile(home.path(), "main", &root);
    let deck = write(&root, "d.md", VALID_DECK);
    let main_file = test_config_dir(home.path()).join("profiles/main.toml");

    for (content, message) in [
        (
            "decks_root = \"decks\"\n",
            "`decks_root` must be an absolute path",
        ),
        ("", "has no `decks_root`"),
    ] {
        std::fs::write(&main_file, content).unwrap();
        let out = raw_alix_env(&["stats", &deck], home.path(), &[]);
        assert!(!out.status.success(), "{content:?}");
        assert!(
            stderr(&out).contains(&format!("profile `main` in {}", main_file.display()))
                && stderr(&out).contains(message),
            "{content:?}: {}",
            stderr(&out)
        );
    }
}

#[test]
fn deck_source_id_from_an_unowned_folder_prefers_the_flag_over_the_default() {
    let home = TempDir::new().unwrap();
    let default_root = home.path().join("default-root");
    let flagged_root = home.path().join("flagged-root");
    let outside = home.path().join("outside");
    std::fs::create_dir_all(flagged_root.join("workspace/decks")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(flagged_root.join("workspace/alix.toml"), "").unwrap();
    std::fs::write(
        flagged_root.join("workspace/decks/d.md"),
        "---\nid: deck-flaggedsource\n---\n## q\na\n",
    )
    .unwrap();
    add_profile(home.path(), "main", &default_root);
    add_profile(home.path(), "flagged", &flagged_root);

    let by_default = alix_in(
        &outside,
        home.path(),
        &["deck", "source", "list", "deck-flaggedsource"],
    );
    let by_flag = alix_in(
        &outside,
        home.path(),
        &[
            "deck",
            "source",
            "list",
            "deck-flaggedsource",
            "--profile",
            "flagged",
        ],
    );

    assert!(
        !by_default.status.success(),
        "the default profile does not hold the deck: {}",
        stdout(&by_default)
    );
    assert!(by_flag.status.success(), "{}", stderr(&by_flag));
}

#[test]
fn trace_generation_in_a_folder_owned_by_another_profile_refuses_the_flag() {
    let home = TempDir::new().unwrap();
    let owner_root = home.path().join("owner-root");
    let other_root = home.path().join("other-root");
    add_profile(home.path(), "owner", &owner_root);
    add_profile(home.path(), "other", &other_root);
    let source = owner_root.join("src");
    std::fs::create_dir_all(&source).unwrap();

    let out = alix_in(
        &owner_root,
        home.path(),
        &[
            "deck",
            "generate",
            "src",
            "--trace",
            "--yes",
            "--profile",
            "other",
        ],
    );

    assert!(!out.status.success(), "{}", stdout(&out));
    assert!(
        stderr(&out).contains("belongs to profile `owner`"),
        "{}",
        stderr(&out)
    );
    assert!(!owner_root.join("explore.md").exists());
    assert!(!other_root.join("explore.md").exists());
}

#[test]
fn two_overlapping_roots_fail_naming_both() {
    let home = TempDir::new().unwrap();
    let root = home.path().join("root");
    add_profile(home.path(), "main", &root);
    add_profile(home.path(), "other", &home.path().join("other-root"));
    let deck = write(&root, "d.md", VALID_DECK);
    std::fs::write(
        test_config_dir(home.path()).join("profiles/other.toml"),
        format!("decks_root = {:?}\n", root),
    )
    .unwrap();

    let out = raw_alix_env(&["stats", &deck], home.path(), &[]);

    assert!(!out.status.success());
    let error = stderr(&out);
    assert!(
        error.contains("overlapping profiles")
            && error.contains("`main`")
            && error.contains("`other`"),
        "{error}"
    );
}

#[test]
fn deck_copy_and_move_cross_two_profiles_but_not_the_outside() {
    let home = TempDir::new().unwrap();
    let a_root = home.path().join("a-root");
    let b_root = home.path().join("b-root");
    add_profile(home.path(), "a", &a_root);
    add_profile(home.path(), "b", &b_root);

    let a_workspace = a_root.join("workspace");
    let b_workspace = b_root.join("workspace");
    for workspace in [&a_workspace, &b_workspace] {
        std::fs::create_dir_all(workspace.join("decks")).unwrap();
        std::fs::write(workspace.join("alix.toml"), "").unwrap();
    }
    let copied = write(
        &a_workspace.join("decks"),
        "copied.md",
        "---\nformat-version: 1\nid: deck-crosscopy\n---\n## q\na\n<!-- id: card-crosscopy -->\n",
    );
    let moved = write(
        &a_workspace.join("decks"),
        "moved.md",
        "---\nformat-version: 1\nid: deck-crossmove\n---\n## q\na\n<!-- id: card-crossmove -->\n",
    );

    let copy = raw_alix_env(
        &["deck", "copy", &copied, b_workspace.to_str().unwrap()],
        home.path(),
        &[],
    );
    assert!(copy.status.success(), "{}", stderr(&copy));
    assert!(Path::new(&copied).is_file());
    assert!(b_workspace.join("decks/copied.md").is_file());

    let move_out = raw_alix_env(
        &[
            "deck",
            "move",
            &moved,
            b_workspace.to_str().unwrap(),
            "--yes",
        ],
        home.path(),
        &[],
    );
    assert!(move_out.status.success(), "{}", stderr(&move_out));
    assert!(!Path::new(&moved).exists());
    assert!(b_workspace.join("decks/moved.md").is_file());

    let outside = TempDir::new().unwrap();
    let outside_workspace = outside.path().join("workspace");
    std::fs::create_dir_all(outside_workspace.join("decks")).unwrap();
    std::fs::write(outside_workspace.join("alix.toml"), "").unwrap();
    let outside_deck = write(&outside_workspace.join("decks"), "outside.md", VALID_DECK);
    let outside_source = raw_alix_env(
        &["deck", "copy", &outside_deck, b_workspace.to_str().unwrap()],
        home.path(),
        &[],
    );
    assert!(!outside_source.status.success());
    assert!(
        stderr(&outside_source).contains("is not inside any profile's decks root"),
        "{}",
        stderr(&outside_source)
    );
    assert!(!b_workspace.join("decks/outside.md").exists());

    let owned_deck = write(
        &a_workspace.join("decks"),
        "owned.md",
        "---\nformat-version: 1\nid: deck-ownedcopy\n---\n## q\na\n<!-- id: card-ownedcopy -->\n",
    );
    let outside_destination = raw_alix_env(
        &[
            "deck",
            "copy",
            &owned_deck,
            outside_workspace.to_str().unwrap(),
        ],
        home.path(),
        &[],
    );
    assert!(!outside_destination.status.success());
    assert!(
        stderr(&outside_destination).contains("is not inside any profile's decks root"),
        "{}",
        stderr(&outside_destination)
    );
    assert!(!outside_workspace.join("decks/owned.md").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn no_question_writes_to_stdout() {
    use std::{io::Write, os::unix::fs::PermissionsExt, process::Stdio};

    let home = TempDir::new().unwrap();
    let decks_root = home.path().join("decks");
    let capture = home.path().join("config-output.txt");
    let runner = home.path().join("first-run.sh");
    std::fs::write(
        &runner,
        "#!/bin/sh\nexec \"$ALIX_BIN\" config > \"$CAPTURE\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o755)).unwrap();

    let mut child = Command::new("script")
        .args(["-q", "-e", "-c", "\"$ALIX_RUNNER\"", "/dev/null"])
        .env("ALIX_RUNNER", &runner)
        .env("ALIX_BIN", env!("CARGO_BIN_EXE_alix"))
        .env("CAPTURE", &capture)
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path())
        .env("XDG_DATA_HOME", home.path())
        .env("XDG_STATE_HOME", home.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(child.stdin.take().unwrap()).unwrap();
    let out = child.wait_with_output().unwrap();

    assert!(out.status.success(), "terminal output: {}", stdout(&out));
    let captured = std::fs::read_to_string(capture).unwrap();
    assert!(captured.contains("profile: main"), "{captured}");
    assert!(
        !captured.contains("wrote profile")
            && !captured.contains("Decks root")
            && !captured.contains("created profile"),
        "the first-run question polluted command stdout: {captured}"
    );
    assert!(
        stdout(&out).contains("created profile `main`"),
        "the terminal should receive the first-run result: {}",
        stdout(&out)
    );

    let added_home = TempDir::new().unwrap();
    let added = raw_alix_env(
        &[
            "profile",
            "add",
            "main",
            "--decks-root",
            decks_root.to_str().unwrap(),
        ],
        added_home.path(),
        &[],
    );
    assert!(added.status.success(), "{}", stderr(&added));
    let first_profile =
        std::fs::read_to_string(test_config_dir(home.path()).join("profiles/main.toml")).unwrap();
    let added_profile =
        std::fs::read_to_string(test_config_dir(added_home.path()).join("profiles/main.toml"))
            .unwrap();
    assert_eq!(added_profile, first_profile);
    assert_eq!(
        "main\n",
        std::fs::read_to_string(test_config_dir(home.path()).join("profiles/default")).unwrap()
    );
    assert_eq!(
        "main\n",
        std::fs::read_to_string(test_config_dir(added_home.path()).join("profiles/default"))
            .unwrap()
    );
}

#[test]
fn an_unexpanded_decks_root_argument_uses_home() {
    let home = TempDir::new().unwrap();
    let out = alix_in(
        home.path(),
        home.path(),
        &["profile", "add", "main", "--decks-root", "~/decks"],
    );

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(home.path().join("decks").is_dir());
    assert!(!home.path().join("~/decks").exists());
    let profile = std::fs::read_to_string(
        test_config_dir(home.path())
            .join("profiles")
            .join("main.toml"),
    )
    .unwrap();
    assert!(
        profile.contains(home.path().join("decks").to_str().unwrap()),
        "{profile}"
    );
}

#[test]
fn tilde_expansion_is_shared_by_flags_and_profile_files() {
    let profile_home = TempDir::new().unwrap();
    let profiles = test_config_dir(profile_home.path()).join("profiles");
    std::fs::create_dir_all(&profiles).unwrap();
    std::fs::write(profiles.join("main.toml"), "decks_root = \"~\"\n").unwrap();
    std::fs::write(profiles.join("default"), "main\n").unwrap();

    let loaded = raw_alix_env(&["config"], profile_home.path(), &[]);
    assert!(loaded.status.success(), "{}", stderr(&loaded));
    assert!(
        stdout(&loaded).contains(profile_home.path().to_str().unwrap()),
        "{}",
        stdout(&loaded)
    );

    let flag_home = TempDir::new().unwrap();
    let rejected = alix_in(
        flag_home.path(),
        flag_home.path(),
        &["profile", "add", "main", "--decks-root", "~someone/decks"],
    );
    assert!(!rejected.status.success());
    assert_eq!(
        "Error: `~<user>` is not supported; give the full path\n",
        stderr(&rejected)
    );
    assert!(!flag_home.path().join("~someone").exists());

    let invalid_home = TempDir::new().unwrap();
    let invalid_profiles = test_config_dir(invalid_home.path()).join("profiles");
    std::fs::create_dir_all(&invalid_profiles).unwrap();
    std::fs::write(
        invalid_profiles.join("main.toml"),
        "decks_root = \"~someone/decks\"\n",
    )
    .unwrap();
    std::fs::write(invalid_profiles.join("default"), "main\n").unwrap();

    let invalid = raw_alix_env(&["config"], invalid_home.path(), &[]);
    assert!(!invalid.status.success());
    assert!(
        stderr(&invalid).contains("`~<user>` is not supported; give the full path")
            && stderr(&invalid).contains("profile `main`")
            && stderr(&invalid).contains(invalid_profiles.join("main.toml").to_str().unwrap()),
        "{}",
        stderr(&invalid)
    );
    assert!(!invalid_home.path().join("~someone").exists());
}

#[test]
fn parent_components_are_refused_in_flags_and_profile_files() {
    let flag_home = TempDir::new().unwrap();
    let root = flag_home.path().join("link/../decks");
    let rejected = raw_alix_env(
        &[
            "profile",
            "add",
            "main",
            "--decks-root",
            root.to_str().unwrap(),
        ],
        flag_home.path(),
        &[],
    );
    assert!(!rejected.status.success());
    assert_eq!(
        "Error: a decks root cannot contain `..`\n",
        stderr(&rejected)
    );
    assert!(!flag_home.path().join("decks").exists());

    let profile_home = TempDir::new().unwrap();
    let profiles = test_config_dir(profile_home.path()).join("profiles");
    std::fs::create_dir_all(&profiles).unwrap();
    std::fs::write(
        profiles.join("main.toml"),
        format!(
            "decks_root = {:?}\n",
            profile_home.path().join("link/../decks")
        ),
    )
    .unwrap();
    std::fs::write(profiles.join("default"), "main\n").unwrap();

    let invalid = raw_alix_env(&["config"], profile_home.path(), &[]);
    assert!(!invalid.status.success());
    assert!(
        stderr(&invalid).contains("a decks root cannot contain `..`")
            && stderr(&invalid).contains("profile `main`")
            && stderr(&invalid).contains(profiles.join("main.toml").to_str().unwrap()),
        "{}",
        stderr(&invalid)
    );
    assert!(!profile_home.path().join("decks").exists());
}

#[test]
fn a_launch_flag_on_another_command_is_refused_after_parsing() {
    let home = TempDir::new().unwrap();
    let rows = [
        (vec!["--port", "9"], "--port"),
        (vec!["--local"], "--local"),
        (vec!["--session", "1"], "--session"),
        (vec!["--log", "http"], "--log"),
        (vec!["--launch-all"], "--launch-all"),
    ];
    for (mut args, flag) in rows {
        args.extend(["stats", "x.md"]);
        let out = raw_alix_env(&args, home.path(), &[]);
        assert!(!out.status.success(), "{args:?}");
        assert!(
            stderr(&out).contains(&format!("`{flag}` applies only when starting a server")),
            "{args:?}: {}",
            stderr(&out)
        );
    }

    for args in [
        &["--port", "9", "profile", "list"][..],
        &["--port", "9", "profile", "add", "x", "--decks-root", "."][..],
        &["--port", "9", "profile", "rename", "x", "y"][..],
        &["--port", "9", "profile", "remove", "x", "--yes"][..],
        &["--port", "9", "profile", "default", "x"][..],
        &["--launch-all", "profile", "x"][..],
    ] {
        let out = raw_alix_env(args, home.path(), &[]);
        assert!(!out.status.success(), "{args:?}");
        let flag = if args[0] == "--launch-all" {
            "--launch-all"
        } else {
            "--port"
        };
        assert!(
            stderr(&out).contains(&format!("`{flag}` applies only when starting a server")),
            "{args:?}: {}",
            stderr(&out)
        );
    }
}

#[cfg(unix)]
#[test]
fn launch_flags_take_effect_on_both_launch_forms() {
    use std::io::BufRead;

    for form in ["bare", "named"] {
        let home = TempDir::new().unwrap();
        let decks = home.path().join("decks");
        std::fs::create_dir_all(&decks).unwrap();
        write(
            &decks,
            "d.md",
            "---\nformat-version: 1\nid: deck-launchflags\n---\n## one\n1\n<!-- id: card-launchone -->\n\n## two\n2\n<!-- id: card-launchtwo -->\n",
        );
        let configured_port = free_local_port();
        let mut override_port = free_local_port();
        while override_port == configured_port {
            override_port = free_local_port();
        }
        install_profile_fixture(
            home.path(),
            "main",
            &decks,
            &format!("[serve]\nport = {configured_port}\n"),
        );

        let mut command = Command::new(env!("CARGO_BIN_EXE_alix"));
        let override_port_arg = override_port.to_string();
        command
            .args([
                "--port",
                &override_port_arg,
                "--local",
                "--session",
                "1",
                "--log",
                "http",
            ])
            .env("HOME", home.path())
            .env("XDG_CONFIG_HOME", home.path())
            .env("XDG_DATA_HOME", home.path())
            .env("XDG_STATE_HOME", home.path())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        if form == "named" {
            command.args(["profile", "main"]);
        }
        let mut child = RunningServer(command.spawn().expect("failed to spawn the alix server"));
        let url = take_server_url(&mut child);
        assert!(
            url.starts_with("http://127.0.0.1:"),
            "{form}: --local did not print a loopback address: {url}"
        );
        let served = served_at(&url);
        let port = served.port;
        assert_eq!(override_port, port, "{form}: --port was ignored");
        #[cfg(target_os = "linux")]
        assert_eq!(
            "0100007F",
            linux_listening_ipv4_address_for_port(&child, port),
            "{form}: --local did not bind the IPv4 loopback interface"
        );

        let stderr = child.stderr.take().expect("stderr was piped");
        let (log_tx, log_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stderr).lines() {
                let Ok(line) = line else { break };
                if line.contains("target=http") {
                    let _ = log_tx.send(line);
                    break;
                }
            }
        });

        let response = server_request(&served, "POST", "/api/select", r#"{"deck":"d.md"}"#);
        let body = response
            .split(|byte| *byte == b'\n')
            .skip_while(|line| *line != b"\r")
            .nth(1)
            .expect("HTTP response has a body");
        let json: serde_json::Value = serde_json::from_slice(body).unwrap_or_else(|error| {
            panic!("{form}: cannot parse response body: {error}: {response:?}")
        });
        assert_eq!(1, json["initial"], "{form}: {json}");

        let log = log_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap_or_else(|_| panic!("{form}: no HTTP timing line reached stderr"));
        assert!(log.contains("target=http"), "{form}: {log}");

        child.kill().expect("failed to stop the server");
        let _ = child.wait();
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_launch_without_local_binds_every_ipv4_interface() {
    let home = TempDir::new().unwrap();
    let decks = home.path().join("decks");
    std::fs::create_dir(&decks).unwrap();
    install_profile_fixture(home.path(), "main", &decks, "");
    let port = free_local_port();
    let mut command = Command::new(env!("CARGO_BIN_EXE_alix"));
    command
        .args(["--port", &port.to_string(), "profile", "main"])
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path())
        .env("XDG_DATA_HOME", home.path())
        .env("XDG_STATE_HOME", home.path())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = RunningServer(command.spawn().expect("failed to spawn the LAN server"));
    let url = take_printed_server_url(&mut child);
    assert!(url.contains(&format!(":{port}")), "{url}");
    assert_eq!(
        "00000000",
        linux_listening_ipv4_address_for_port(&child, port),
        "a launch without --local did not bind the IPv4 unspecified address"
    );
}

#[test]
fn port_with_launch_all_is_refused() {
    let home = TempDir::new().unwrap();
    let out = raw_alix_env(&["--port", "9", "--launch-all"], home.path(), &[]);
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("per-server launch flags cannot be used with `--launch-all`"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn law_an_unowned_path_gets_one_refusal_with_or_without_profiles() {
    let outside = tempfile::tempdir().unwrap();
    let loose = write(outside.path(), "loose.md", VALID_DECK);
    let workspace = outside.path().join("course");
    std::fs::create_dir_all(workspace.join("decks")).unwrap();
    std::fs::write(workspace.join("alix.toml"), "").unwrap();
    let member = write(&workspace.join("decks"), "member.md", VALID_DECK);
    let suggested = outside.path().display().to_string();

    for profiles_exist in [false, true] {
        let home = TempDir::new().unwrap();
        if profiles_exist {
            add_profile(home.path(), "main", &home.path().join("owned"));
        }
        for (label, path) in [("a loose deck", &loose), ("a workspace member", &member)] {
            let out = raw_alix_env(&["stats", path], home.path(), &[]);
            let message = stderr(&out);
            let step = format!("{label}, profiles_exist={profiles_exist}: {message}");
            assert!(!out.status.success(), "{step}");
            assert!(
                message.contains("is not inside any profile's decks root"),
                "{step}"
            );
            assert!(
                message.contains(&format!(
                    "`alix profile add <name> --decks-root {suggested}`"
                )),
                "the hint must name the folder a profile would need: {step}"
            );
            assert_eq!(
                profiles_exist,
                message.contains("or move it into a decks root (`alix profile list` shows them)"),
                "moving is offered only where a decks root exists: {step}"
            );
            assert!(!message.contains("no profile yet"), "{step}");
        }
        assert_eq!(
            profiles_exist,
            test_config_dir(home.path()).join("profiles").exists(),
            "an unowned path must create no profile"
        );
    }
}

#[test]
fn an_unowned_path_is_refused_but_doctor_on_an_unowned_deck_runs() {
    let home = TempDir::new().unwrap();
    let owned = home.path().join("owned");
    add_profile(home.path(), "main", &owned);
    let outside = tempfile::tempdir().unwrap();
    let deck = write(outside.path(), "outside.md", VALID_DECK);

    let stats = raw_alix_env(&["stats", &deck], home.path(), &[]);
    assert!(!stats.status.success());
    assert!(
        stderr(&stats).contains("is not inside any profile's decks root"),
        "stderr: {}",
        stderr(&stats)
    );

    for args in [
        vec!["doctor", deck.as_str()],
        vec!["doctor", deck.as_str(), "--normalize"],
    ] {
        let doctor = raw_alix_env(&args, home.path(), &[]);
        assert!(
            doctor.status.success(),
            "{args:?}: stderr: {}",
            stderr(&doctor)
        );
    }
}

#[test]
fn launch_all_without_profiles_reports_the_creation_command() {
    let home = TempDir::new().unwrap();

    let out = alix_env(&["--launch-all"], home.path(), &[]);

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert_eq!(
        "no profiles to launch; create one with `alix profile add <name>`\n",
        stdout(&out)
    );
}

#[test]
fn bare_launch_uses_the_named_default_profile_config() {
    let home = TempDir::new().unwrap();
    let decks = home.path().join("decks");
    add_profile(home.path(), "named", &decks);
    let config_dir = test_config_dir(home.path());
    let profiles = config_dir.join("profiles");
    std::fs::write(
        profiles.join("named.toml"),
        format!(
            "decks_root = {:?}\n[review]\nnamed_profile_only = true\n",
            decks.canonicalize().unwrap()
        ),
    )
    .unwrap();
    std::fs::write(
        config_dir.join("config.toml"),
        "[review]\nretention = 0.8\n",
    )
    .unwrap();

    let out = raw_alix_env(&[], home.path(), &[]);

    assert!(!out.status.success(), "stdout: {}", stdout(&out));
    let error = stderr(&out);
    assert!(error.contains("named.toml"), "stderr: {error}");
    assert!(error.contains("named_profile_only"), "stderr: {error}");
    assert!(!error.contains("config.toml"), "stderr: {error}");
}

#[test]
fn check_accepts_a_valid_deck() {
    let dir = TempDir::new().unwrap();
    let deck = write(dir.path(), "math.md", VALID_DECK);
    let out = alix(&["doctor", &deck]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(stdout(&out).contains("1 cards"), "stdout: {}", stdout(&out));
}

#[test]
fn doctor_reports_an_unknown_locator_key_as_an_error_in_plain_and_repair_mode() {
    let dir = TempDir::new().unwrap();
    std::fs::create_dir_all(dir.path().join("a")).unwrap();
    std::fs::create_dir_all(dir.path().join("b")).unwrap();
    write(&dir.path().join("a"), "x.txt", "one\n");
    write(&dir.path().join("b"), "y.txt", "two\n");
    let deck = write(
        dir.path(),
        "d.md",
        "---\ncite:\n  - a: a\n  - b: b\n---\n\n## q\nanswer\n<!-- at: c:x.txt:1 -->\n",
    );

    let plain = alix(&["doctor", &deck]);
    assert!(
        !plain.status.success(),
        "plain doctor: stdout {}\nstderr {}",
        stdout(&plain),
        stderr(&plain)
    );
    let repair = alix(&["doctor", &deck, "--repair-cite-locators"]);
    assert!(
        !repair.status.success(),
        "repair doctor: stdout {}\nstderr {}",
        stdout(&repair),
        stderr(&repair)
    );
}

#[test]
fn plain_doctor_errors_when_a_fingerprinted_whole_file_live_citation_disappears() {
    let dir = TempDir::new().unwrap();
    let source = write(dir.path(), "notes.txt", "one\n");
    let deck = write(
        dir.path(),
        "d.md",
        "---\ncite:\n  - src: .\n---\n\n## q\nanswer\n<!-- at: src:notes.txt -->\n",
    );

    let repair = alix(&["doctor", &deck, "--repair-cite-locators"]);
    assert!(
        repair.status.success(),
        "repair doctor: stdout {}\nstderr {}",
        stdout(&repair),
        stderr(&repair)
    );
    assert!(
        std::fs::read_to_string(&deck)
            .unwrap()
            .contains("fingerprint: "),
        "repair doctor must stamp the live citation"
    );
    std::fs::remove_file(source).unwrap();

    let plain = alix(&["doctor", &deck]);
    assert!(
        !plain.status.success(),
        "plain doctor: stdout {}\nstderr {}",
        stdout(&plain),
        stderr(&plain)
    );
}

#[test]
fn deck_copy_lands_the_public_deck_and_reports_the_boundary() {
    let dir = TempDir::new().unwrap();
    let source = dir.path().join("source");
    let destination = dir.path().join("destination");
    std::fs::create_dir_all(source.join("decks")).unwrap();
    std::fs::create_dir_all(destination.join("decks")).unwrap();
    std::fs::write(source.join("alix.toml"), "").unwrap();
    std::fs::write(destination.join("alix.toml"), "").unwrap();
    let deck = write(
        &source.join("decks"),
        "facts.md",
        "---\nformat-version: 1\nid: deck-deck1\n---\n## q\nanswer\n<!-- id: card-card1 -->\n",
    );

    let out = alix_for(
        dir.path(),
        &["deck", "copy", &deck, destination.to_str().unwrap()],
    );

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("progress moved: no"),
        "stdout: {}",
        stdout(&out)
    );
    assert!(destination.join("decks/facts.md").is_file());
    assert!(Path::new(&deck).is_file());
}

#[test]
fn deck_copy_refuses_a_cited_key_that_resolves_to_another_root_in_the_destination() {
    let dir = TempDir::new().unwrap();
    let source = dir.path().join("source");
    let destination = dir.path().join("destination");
    for workspace in [&source, &destination] {
        std::fs::create_dir_all(workspace.join("decks")).unwrap();
        std::fs::create_dir_all(workspace.join("crates")).unwrap();
        std::fs::write(workspace.join("alix.toml"), "[cite]\ncode = \"crates\"\n").unwrap();
    }
    let deck = write(
        &source.join("decks"),
        "facts.md",
        "---\nformat-version: 1\nid: deck-deck1\n---\n## q\nanswer\n<!-- at: code:x.txt:1 -->\n<!-- id: card-card1 -->\n",
    );

    let out = alix_for(
        dir.path(),
        &["deck", "copy", &deck, destination.to_str().unwrap()],
    );

    assert!(!out.status.success(), "stdout: {}", stdout(&out));
    let from = source.canonicalize().unwrap().join("crates");
    let to = destination.canonicalize().unwrap().join("crates");
    assert!(
        stderr(&out).contains(&format!(
            "`cite:` key `code` resolves to {} in the source workspace but to {} in the destination",
            from.display(),
            to.display()
        )),
        "stderr: {}",
        stderr(&out)
    );
    assert!(!destination.join("decks/facts.md").exists());
}

#[test]
fn deck_move_requires_confirmation_and_reports_progress() {
    let dir = TempDir::new().unwrap();
    let source = dir.path().join("source");
    let destination = dir.path().join("destination");
    std::fs::create_dir_all(source.join("decks")).unwrap();
    std::fs::create_dir_all(destination.join("decks")).unwrap();
    std::fs::write(source.join("alix.toml"), "").unwrap();
    std::fs::write(destination.join("alix.toml"), "").unwrap();
    let deck = write(
        &source.join("decks"),
        "facts.md",
        "---\nformat-version: 1\nid: deck-deck1\n---\n## q\nanswer\n<!-- id: card-card1 -->\n",
    );
    write_progress_document(&source, "deck-deck1", "facts.md", "");

    let refused = alix_for(
        dir.path(),
        &["deck", "move", &deck, destination.to_str().unwrap()],
    );

    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains("pass --yes"),
        "stderr: {}",
        stderr(&refused)
    );
    assert!(Path::new(&deck).is_file());

    let moved = alix_for(
        dir.path(),
        &[
            "deck",
            "move",
            &deck,
            destination.to_str().unwrap(),
            "--yes",
        ],
    );

    assert!(moved.status.success(), "stderr: {}", stderr(&moved));
    assert!(
        stdout(&moved).contains("progress moved: yes"),
        "stdout: {}",
        stdout(&moved)
    );
    assert!(!Path::new(&deck).exists());
    assert!(destination.join("decks/facts.md").is_file());
    assert!(destination.join(".alix/progress/deck-deck1.json").is_file());
}

#[test]
fn alix_review_is_not_a_command() {
    let out = alix(&["review", "x.md"]);
    assert!(
        !out.status.success(),
        "`alix review` should not be a command"
    );
}

#[test]
fn check_rejects_a_malformed_deck() {
    let dir = TempDir::new().unwrap();
    // A card front with no answer line is a parse error.
    let deck = write(dir.path(), "broken.md", "## a front with no answer\n");
    let out = alix(&["doctor", &deck]);
    assert!(
        !out.status.success(),
        "a malformed deck should fail the check"
    );
    assert!(stderr(&out).contains("error:"), "stderr: {}", stderr(&out));
}

#[test]
fn doctor_warns_about_a_malformed_deadline_without_failing() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    std::fs::write(
        ws.join("alix.local.toml"),
        "[review]\ndeadline = \"soonish\"\n",
    )
    .unwrap();
    std::fs::create_dir(ws.join("decks")).unwrap();
    write(&ws.join("decks"), "cards.md", VALID_DECK);
    let out = alix_for(ws, &["doctor", ws.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "warnings should not fail the doctor check"
    );
    let err = stderr(&out);
    assert!(err.contains("deadline"), "stderr: {err}");
    assert!(err.contains("warning"), "stderr: {err}");
}

#[test]
fn doctor_reports_every_way_a_personal_file_can_be_wrong() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    std::fs::create_dir(ws.join("decks")).unwrap();
    let decks = ws.join("decks");
    std::fs::write(
        decks.join("spanish.md"),
        "---\nformat-version: 1\nid: deck-spanishspanishspanishspa\n---\n\
         ## darse cuenta\nto realise\n<!-- id: card-onetwothreefourfivesixsev -->\n",
    )
    .unwrap();
    // A note for a card that exists nowhere, and a card copying the deck's id.
    std::fs::write(
        decks.join("spanish.local.md"),
        "---\nformat-version: 1\nfor: deck-spanishspanishspanishspa\n---\n\n\
         <!-- note: card-gonegonegonegonegonegonego -->\n> [!NOTE]\n> addressed to nothing\n\n\
         ## a copy\nmine\n<!-- topic: deck-spanishspanishspanishspa -->\n\
         <!-- id: card-onetwothreefourfivesixsev -->\n",
    )
    .unwrap();
    // Names a deck that is not here at all.
    std::fs::write(
        decks.join("german.local.md"),
        "---\nformat-version: 1\nfor: deck-nosuchdecknosuchdecknos\n---\n\n\
         <!-- note: card-onetwothreefourfivesixsev -->\n> [!NOTE]\n> stray\n",
    )
    .unwrap();

    let out = alix_for(ws, &["doctor", ws.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "warnings should not fail the doctor check; stderr: {}",
        stderr(&out)
    );
    let err = stderr(&out);
    assert!(
        err.contains("card-gonegonegonegonegonegonego"),
        "the orphan note is reported: {err}"
    );
    assert!(
        err.contains("spanish.local.md") && err.contains("already in"),
        "the duplicate card id is reported: {err}"
    );
    assert!(
        err.contains("german.local.md"),
        "the file naming an absent deck is reported: {err}"
    );
}

fn spanish_workspace(sidecar: &str) -> (TempDir, std::path::PathBuf) {
    let dir = TempDir::new().unwrap();
    let ws = dir.path();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    std::fs::create_dir(ws.join("decks")).unwrap();
    let deck = ws.join("decks").join("spanish.md");
    std::fs::write(
        &deck,
        "---\nformat-version: 1\nid: deck-spanishspanishspanishspa\n---\n\
         ## darse cuenta\nto realise\n<!-- id: card-onetwothreefourfivesixsev -->\n",
    )
    .unwrap();
    std::fs::write(alix::personal::sidecar_path(&deck), sidecar).unwrap();
    (dir, deck)
}

#[test]
fn a_sidecar_card_without_a_topic_line_is_skipped_alone_with_a_load_warning_and_a_doctor_error() {
    let sidecar = "---\nformat-version: 1\nfor: deck-spanishspanishspanishspa\n---\n\n\
                   ## one\nx\n<!-- topic: deck-spanishspanishspanishspa -->\n\
                   <!-- id: card-aaaaaaaaaaaaaaaaaaaaaaaaaa -->\n\n\
                   ## two\nx\n<!-- id: card-bbbbbbbbbbbbbbbbbbbbbbbbbb -->\n\n\
                   ## three\nx\n<!-- topic: deck-spanishspanishspanishspa -->\n\
                   <!-- id: card-cccccccccccccccccccccccccc -->\n";
    let (dir, deck) = spanish_workspace(sidecar);
    let bad_line = 1 + sidecar
        .lines()
        .position(|line| line.contains("card-bbbb"))
        .unwrap();
    let expected = format!(
        "{}:{bad_line}: personal card has no topic line",
        alix::personal::sidecar_path(&deck).display()
    );

    let personal = alix::personal::read(&deck, "spanish.md");
    assert_eq!(
        vec![
            Some("card-aaaaaaaaaaaaaaaaaaaaaaaaaa".to_string()),
            Some("card-cccccccccccccccccccccccccc".to_string()),
        ],
        personal
            .cards
            .iter()
            .map(|parsed| parsed.card.id())
            .collect::<Vec<_>>(),
        "load: the two cards with a topic line still load"
    );
    assert_eq!(
        vec![expected.clone()],
        personal.warnings,
        "load: the warning names the card's id line"
    );

    let out = alix_for(dir.path(), &["doctor", dir.path().to_str().unwrap()]);
    let err = stderr(&out);
    assert!(
        !out.status.success(),
        "doctor: an error fails the check: {err}"
    );
    assert_eq!(
        1,
        err.lines()
            .filter(|line| *line == format!("error: {expected}"))
            .count(),
        "doctor: one error names the line: {err}"
    );
    assert!(err.contains("1 error(s)"), "doctor: only that error: {err}");
}

#[test]
fn a_sidecar_card_naming_an_unknown_topic_joins_the_leading_topic_and_doctor_warns() {
    let (dir, deck) = spanish_workspace(
        "---\nformat-version: 1\nfor: deck-spanishspanishspanishspa\n---\n\n\
         ## mine\nx\n<!-- topic: topic-zzz -->\n<!-- id: card-aaaaaaaaaaaaaaaaaaaaaaaaaa -->\n",
    );
    let loaded = alix::deck::Deck::load(&deck).unwrap();

    let bound = alix::assemble::personal_cards(&loaded);
    assert_eq!(
        vec![(Some("card-aaaaaaaaaaaaaaaaaaaaaaaaaa".to_string()), 0)],
        bound
            .cards
            .iter()
            .map(|card| (card.id(), card.topic))
            .collect::<Vec<_>>(),
        "bind: the card counts in the leading topic"
    );
    let [warning] = bound.warnings.as_slice() else {
        panic!("bind: one warning: {:?}", bound.warnings);
    };
    assert!(
        warning.ends_with(
            "spanish.local.md:8: sidecar card `card-aaaaaaaaaaaaaaaaaaaaaaaaaa` names topic \
             `topic-zzz`, which is not in the deck; it counts in the leading topic"
        ),
        "bind: {warning}"
    );

    let out = alix_for(dir.path(), &["doctor", dir.path().to_str().unwrap()]);
    let err = stderr(&out);
    assert!(out.status.success(), "doctor: a warning never fails: {err}");
    assert!(
        err.lines()
            .any(|line| line == format!("warning: {warning}")),
        "doctor prints the same line: {err}"
    );
}

#[test]
fn reset_orphans_removes_an_orphaned_topic_result_and_keeps_live_ones() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    std::fs::create_dir(ws.join("decks")).unwrap();
    let deck = write(
        &ws.join("decks"),
        "d.md",
        "---\nformat-version: 1\nid: deck-d\n---\n# A\n<!-- id: topic-a -->\n\n## a\n1\n<!-- id: card-a1 -->\n",
    );
    let mut store = deck_store(&deck);
    record_topic_result(&mut store, "deck-d", "topic-a", true);
    record_topic_result(&mut store, "deck-d", "topic-gone", false);
    store.save().unwrap();

    let out = alix_for(ws, &["reset", "--orphans", ws.to_str().unwrap(), "--yes"]);

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("Reset 1 orphaned key(s)."),
        "only the gone topic's result is an orphan: {}",
        stdout(&out)
    );
    let reloaded = deck_store(&deck);
    assert_eq!(
        Some(true),
        reloaded.topic_result("deck-d", "topic-a").map(|r| r.pass),
        "the live topic's result stays"
    );
    assert_eq!(None, reloaded.topic_result("deck-d", "topic-gone"));
}

#[test]
fn a_personal_card_without_a_topic_line_keeps_its_progress_through_reset_orphans() {
    let (dir, deck) = spanish_workspace(
        "---\nformat-version: 1\nfor: deck-spanishspanishspanishspa\n---\n\n\
         ## mine\nx\n<!-- id: card-bbbbbbbbbbbbbbbbbbbbbbbbbb -->\n",
    );
    let mut store = deck_store(deck.to_str().unwrap());
    store.get_or_insert("card-bbbbbbbbbbbbbbbbbbbbbbbbbb");
    store.save().unwrap();

    let doctor = alix_for(dir.path(), &["doctor", dir.path().to_str().unwrap()]);
    assert!(
        !stderr(&doctor).contains("orphaned store key (card) `card-bbbb"),
        "doctor: a key held by a card in the file is no orphan: {}",
        stderr(&doctor)
    );
    let reset = alix_for(
        dir.path(),
        &["reset", "--orphans", dir.path().to_str().unwrap(), "--yes"],
    );
    assert!(
        stdout(&reset).contains("No orphaned progress to reset."),
        "reset: nothing to reset: {}",
        stdout(&reset)
    );
    let after = std::fs::read_to_string(store.path()).unwrap();
    assert!(
        after.contains("card-bbbbbbbbbbbbbbbbbbbbbbbbbb"),
        "reset: the skipped card keeps its history: {after}"
    );
}

#[test]
fn a_topic_line_outside_any_personal_card_is_a_load_warning_and_a_doctor_error() {
    let sidecar = "---\nformat-version: 1\nfor: deck-spanishspanishspanishspa\n---\n\n\
                   <!-- topic: deck-spanishspanishspanishspa -->\n\n\
                   ## mine\nx\n<!-- topic: deck-spanishspanishspanishspa -->\n\
                   <!-- id: card-aaaaaaaaaaaaaaaaaaaaaaaaaa -->\n";
    let (dir, deck) = spanish_workspace(sidecar);
    let expected = format!(
        "{}:6: personal topic line belongs to no card",
        alix::personal::sidecar_path(&deck).display()
    );

    let personal = alix::personal::read(&deck, "spanish.md");
    assert_eq!(vec![expected.clone()], personal.warnings, "load");
    assert_eq!(1, personal.cards.len(), "load: the card below still loads");

    let out = alix_for(dir.path(), &["doctor", dir.path().to_str().unwrap()]);
    let err = stderr(&out);
    assert!(
        err.lines().any(|line| line == format!("error: {expected}")),
        "doctor: {err}"
    );
}

#[test]
fn doctor_reports_a_personal_note_that_opens_with_no_badge_line() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    std::fs::create_dir(ws.join("decks")).unwrap();
    let decks = ws.join("decks");
    std::fs::write(
        decks.join("spanish.md"),
        "---\nformat-version: 1\nid: deck-spanishspanishspanishspa\n---\n\
         ## darse cuenta\nto realise\n<!-- id: card-onetwothreefourfivesixsev -->\n",
    )
    .unwrap();
    std::fs::write(
        decks.join("spanish.local.md"),
        "---\nformat-version: 1\nfor: deck-spanishspanishspanishspa\n---\n\n\
         <!-- note: card-onetwothreefourfivesixsev -->\n> no badge above me\n\n\
         <!-- note: card-onetwothreefourfivesixsev -->\n> [!TIP]\n> badged\n",
    )
    .unwrap();

    let out = alix_for(ws, &["doctor", ws.to_str().unwrap()]);
    assert!(out.status.success(), "a warning never fails doctor");
    let err = stderr(&out);
    assert!(
        err.contains("spanish.local.md:6: the note for `card-onetwothreefourfivesixsev` opens with no badge line"),
        "the unbadged run is reported by line and card: {err}"
    );
    assert_eq!(
        1,
        err.matches("opens with no badge line").count(),
        "the badged run beside it is not reported: {err}"
    );
}

#[test]
fn doctor_does_not_report_a_personal_cards_progress_as_orphaned() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    std::fs::create_dir(ws.join("decks")).unwrap();
    let deck = write(&ws.join("decks"), "math.md", VALID_DECK);
    let id = sample_personal_card(&deck, "deck-mathdeck");
    let mut store = deck_store(&deck);
    store.get_or_insert(&id);
    store.save().unwrap();

    let out = alix_for(ws, &["doctor", ws.to_str().unwrap()]);

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        !stderr(&out).contains(&format!("orphaned store key (card) `{id}`")),
        "a live personal card must own its progress: {}",
        stderr(&out)
    );
}

#[test]
fn doctor_reports_a_moved_excerpt_only_on_request_and_repair_rebases_it_without_touching_the_evidence()
 {
    // The frozen bytes are intact, only further down the file. Nothing about
    // the evidence changed, so the address is the only thing to correct.
    let dir = TempDir::new().unwrap();
    let ws = dir.path();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    std::fs::create_dir(ws.join("decks")).unwrap();
    let source = ws.join("notes.md");
    std::fs::write(
        &source,
        "the cited paragraph
",
    )
    .unwrap();

    let deck = ws.join("decks/d.md");
    std::fs::write(
        &deck,
        "---\nformat-version: 1\ncite:\n  - src: .\n---\n## q\na\n<!-- at: src:notes.md:1 -->\n",
    )
    .unwrap();
    let alix_bin = |args: &[&str]| alix_for(ws, args);
    assert!(
        alix_bin(&["deck", "init", deck.to_str().unwrap()])
            .status
            .success()
    );

    let stamped = std::fs::read_to_string(&deck).unwrap();
    let frozen: String = stamped
        .lines()
        .find(|l| l.contains("<!-- at:"))
        .expect("a stamped citation")
        .to_string();
    assert!(frozen.contains("fingerprint:"), "{frozen}");

    // Push the cited line down; its bytes are untouched.
    std::fs::write(
        &source,
        "a new first line
another
the cited paragraph
",
    )
    .unwrap();

    let out = alix_bin(&["doctor", ws.to_str().unwrap()]);
    assert!(
        out.status.success() && !stderr(&out).contains("frozen excerpt"),
        "plain doctor is quiet about frozen drift: {}",
        stderr(&out)
    );

    let out = alix_bin(&[
        "doctor",
        ws.to_str().unwrap(),
        "--warn-on-cite-locator-drift",
    ]);
    assert!(
        out.status.success() && stderr(&out).contains("is intact but now at lines 3"),
        "the flag reports a moved excerpt as a warning: {}",
        stderr(&out)
    );

    let out = alix_bin(&["doctor", ws.to_str().unwrap(), "--repair-cite-locators"]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));

    let repaired = std::fs::read_to_string(&deck).unwrap();
    let line = repaired
        .lines()
        .find(|l| l.contains("<!-- at:"))
        .expect("the citation survives");
    assert!(
        line.contains("src:notes.md:3"),
        "rebased to its new lines: {line}"
    );
    assert_eq!(
        frozen.split("fingerprint:").nth(1),
        line.split("fingerprint:").nth(1),
        "the evidence must be byte-identical; only the address may move"
    );
    assert!(
        !stderr(&alix_bin(&[
            "doctor",
            ws.to_str().unwrap(),
            "--warn-on-cite-locator-drift"
        ]))
        .contains("frozen excerpt"),
        "the drift is gone after the repair"
    );
}

#[test]
fn doctor_drift_flag_reports_a_frozen_range_whose_length_no_longer_matches_its_asset() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    std::fs::create_dir(ws.join("decks")).unwrap();
    std::fs::write(ws.join("notes.md"), "one\ntwo\nthree\n").unwrap();
    let deck = ws.join("decks/d.md");
    std::fs::write(
        &deck,
        "---\nformat-version: 1\ncite:\n  - src: .\n---\n\
         ## q\na\n<!-- at: src:notes.md:1-2 -->\n",
    )
    .unwrap();
    let initialized = alix_for(ws, &["deck", "init", deck.to_str().unwrap()]);
    assert!(
        initialized.status.success(),
        "stderr: {}",
        stderr(&initialized)
    );

    let frozen = std::fs::read_to_string(&deck).unwrap();
    std::fs::write(
        &deck,
        frozen.replace("src:notes.md:1-2", "src:notes.md:1-3"),
    )
    .unwrap();

    let out = alix_for(
        ws,
        &[
            "doctor",
            ws.to_str().unwrap(),
            "--warn-on-cite-locator-drift",
        ],
    );
    assert!(
        out.status.success() && stderr(&out).contains("frozen excerpt"),
        "the frozen object has two lines but its locator now claims three: {}",
        stderr(&out)
    );
}

#[test]
fn deck_init_mints_topic_ids_and_doctor_is_then_quiet_about_them() {
    let dir = TempDir::new().unwrap();
    let deck = dir.path().join("d.md");
    std::fs::write(&deck, "# A\nprose\n## q\na\n# B\n## r\nb\n").unwrap();
    let initialized = alix_for(dir.path(), &["deck", "init", deck.to_str().unwrap()]);
    assert!(
        initialized.status.success(),
        "init: {}",
        stderr(&initialized)
    );
    assert!(
        String::from_utf8_lossy(&initialized.stdout).contains("(2 card ids, 2 topic ids assigned)"),
        "init: {}",
        String::from_utf8_lossy(&initialized.stdout)
    );
    let text = std::fs::read_to_string(&deck).unwrap();
    assert_eq!(
        2,
        text.matches("<!-- id: topic-").count(),
        "init: one marker per topic: {text}"
    );
    let out = alix_for(dir.path(), &["doctor", dir.path().to_str().unwrap()]);
    let report = stderr(&out);
    assert!(out.status.success(), "doctor: {report}");
    assert!(
        !report.contains("topic"),
        "doctor: quiet about topics: {report}"
    );
}

#[test]
fn doctor_repair_restores_the_frozen_width_for_an_all_blank_range() {
    for authored_range in ["2", "2-4"] {
        let dir = TempDir::new().unwrap();
        let ws = dir.path();
        std::fs::write(ws.join("alix.toml"), "").unwrap();
        std::fs::create_dir(ws.join("decks")).unwrap();
        std::fs::write(ws.join("notes.md"), "heading\n\n\nfooter\n").unwrap();
        let deck = ws.join("decks/d.md");
        std::fs::write(
            &deck,
            "---\nformat-version: 1\ncite:\n  - src: .\n---\n\
             ## q\na\n<!-- at: src:notes.md:2-3 -->\n",
        )
        .unwrap();
        let initialized = alix_for(ws, &["deck", "init", deck.to_str().unwrap()]);
        assert!(
            initialized.status.success(),
            "stderr: {}",
            stderr(&initialized)
        );

        let frozen = std::fs::read_to_string(&deck).unwrap();
        std::fs::write(
            &deck,
            frozen.replace(
                "src:notes.md:2-3",
                &format!("src:notes.md:{authored_range}"),
            ),
        )
        .unwrap();

        let repaired = alix_for(
            ws,
            &["doctor", ws.to_str().unwrap(), "--repair-cite-locators"],
        );
        assert!(repaired.status.success(), "stderr: {}", stderr(&repaired));
        assert!(
            std::fs::read_to_string(&deck)
                .unwrap()
                .contains("at: src:notes.md:2-3 "),
            "repair must restore the two-line frozen width"
        );

        let checked = alix_for(
            ws,
            &[
                "doctor",
                ws.to_str().unwrap(),
                "--warn-on-cite-locator-drift",
            ],
        );
        assert!(
            checked.status.success() && !stderr(&checked).contains("frozen excerpt"),
            "the repaired valid range must be drift-clean: {}",
            stderr(&checked)
        );
    }
}

#[test]
fn doctor_repair_does_not_hide_an_all_blank_range_that_runs_past_eof() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    std::fs::create_dir(ws.join("decks")).unwrap();
    let source = ws.join("notes.md");
    std::fs::write(&source, "heading\n\n\n").unwrap();
    let deck = ws.join("decks/d.md");
    std::fs::write(
        &deck,
        "---\nformat-version: 1\ncite:\n  - src: .\n---\n\
         ## q\na\n<!-- at: src:notes.md:2-3 -->\n",
    )
    .unwrap();
    let initialized = alix_for(ws, &["deck", "init", deck.to_str().unwrap()]);
    assert!(
        initialized.status.success(),
        "stderr: {}",
        stderr(&initialized)
    );

    let frozen = std::fs::read_to_string(&deck).unwrap();
    std::fs::write(&deck, frozen.replace("src:notes.md:2-3", "src:notes.md:2")).unwrap();
    std::fs::write(&source, "heading\n\n").unwrap();

    let repaired = alix_for(
        ws,
        &["doctor", ws.to_str().unwrap(), "--repair-cite-locators"],
    );
    assert!(repaired.status.success(), "stderr: {}", stderr(&repaired));
    assert!(
        !std::fs::read_to_string(&deck)
            .unwrap()
            .contains("at: src:notes.md:2-3 "),
        "repair must not write a range whose last line does not exist"
    );
}

#[test]
fn the_sekien_on_path_freezes_a_diagram_at_init_and_refreezes_a_stale_one_on_repair() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    add_profile(home.path(), "main", dir.path());
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let svg = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/labeled-sekien.svg"),
    )
    .unwrap();
    let rendered = dir.path().join("sekien-out");
    std::fs::write(&rendered, format!("<!-- {{\"id\": 1}} -->\n{svg}")).unwrap();
    let sekien = bin.join("sekien");
    std::fs::write(
        &sekien,
        format!("#!/bin/sh\ncat >/dev/null; cat {}\n", rendered.display()),
    )
    .unwrap();
    std::fs::set_permissions(&sekien, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());

    let graph = ws.join("decks/graph.md");
    std::fs::write(
        &graph,
        "---\nformat-version: 1\nid: \"deck-graph\"\n---\n## q\n```mermaid\nflowchart LR\n A-->B\n```\nanswer\n",
    )
    .unwrap();
    let plain = ws.join("decks/plain.md");
    std::fs::write(
        &plain,
        "---\nformat-version: 1\nid: \"deck-plain\"\n---\n## q\nanswer\n",
    )
    .unwrap();

    let out = alix_env(
        &["deck", "init", graph.to_str().unwrap()],
        home.path(),
        &[("PATH", &path)],
    );
    assert!(out.status.success(), "graph init stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("Frozen 1 diagram(s)"),
        "graph init: the default renderer froze the one diagram: {}",
        stdout(&out)
    );
    assert!(
        std::fs::read_to_string(&graph)
            .unwrap()
            .contains("<!-- diagram: fingerprint:"),
        "graph init: the deck carries the diagram stamp"
    );

    let out = alix_env(
        &["deck", "init", plain.to_str().unwrap()],
        home.path(),
        &[("PATH", &path)],
    );
    assert!(out.status.success(), "plain init stderr: {}", stderr(&out));
    assert!(
        !stdout(&out).contains("Frozen"),
        "plain init: no diagram, no frozen line: {}",
        stdout(&out)
    );

    let stale = std::fs::read_to_string(&graph)
        .unwrap()
        .replace(" A-->B\n", " A-->C\n");
    std::fs::write(&graph, stale).unwrap();
    let repair = || {
        alix_env(
            &["doctor", "--repair-diagrams", graph.to_str().unwrap()],
            home.path(),
            &[("PATH", &path)],
        )
    };
    let out = repair();
    assert!(
        out.status.success(),
        "stale repair stderr: {}",
        stderr(&out)
    );
    assert!(
        stdout(&out).contains("re-froze 1 diagram(s)"),
        "stale repair: the edited fence is frozen again: {}",
        stdout(&out)
    );

    let out = repair();
    assert!(
        out.status.success(),
        "fresh repair stderr: {}",
        stderr(&out)
    );
    assert!(
        !stdout(&out).contains("re-froze"),
        "fresh repair: nothing to freeze, no re-froze line: {}",
        stdout(&out)
    );
}

#[test]
fn each_order_repair_alone_runs_on_a_workspace_path() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    std::fs::create_dir(ws.join("decks")).unwrap();
    let front = ws.join("decks/front.md");
    std::fs::write(&front, "---\nid: \"deck-front\"\ntitle: T\n---\n## q\na\n").unwrap();
    let comments = ws.join("decks/comments.md");
    std::fs::write(
        &comments,
        "---\ntitle: C\nid: \"deck-comments\"\n---\n## q\na\n<!-- id: card-x -->\n<!-- reveal: line -->\n",
    )
    .unwrap();
    std::fs::write(
        ws.join("decks/skipped.md"),
        "---\n# a remark\nid: \"deck-skipped\"\n---\n## q\na\n",
    )
    .unwrap();

    let out = alix_for(
        ws,
        &["doctor", ws.to_str().unwrap(), "--repair-frontmatter-order"],
    );
    assert_eq!(
        1,
        stderr(&out).matches("frontmatter left as-is").count(),
        "frontmatter flag alone: the repair runs once per deck: {}",
        stderr(&out)
    );
    assert!(
        stdout(&out).contains("reordered frontmatter"),
        "frontmatter flag alone: {}{}",
        stdout(&out),
        stderr(&out)
    );
    assert!(
        std::fs::read_to_string(&front)
            .unwrap()
            .starts_with("---\ntitle: T\nid: \"deck-front\"\n"),
        "frontmatter flag alone: the deck is written"
    );

    let out = alix_for(
        ws,
        &["doctor", ws.to_str().unwrap(), "--repair-comment-order"],
    );
    assert!(
        stdout(&out).contains("reordered comment machinery"),
        "comment flag alone: {}{}",
        stdout(&out),
        stderr(&out)
    );
    assert!(
        std::fs::read_to_string(&comments)
            .unwrap()
            .ends_with("<!-- reveal: line -->\n<!-- id: card-x -->\n"),
        "comment flag alone: the deck is written"
    );
}

#[test]
fn workspace_init_writes_both_documented_manifests() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path().join("fresh");
    let out = alix_for(
        dir.path(),
        &["workspace", "init", ws.to_str().unwrap(), "--title", "T"],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let manifest = std::fs::read_to_string(ws.join("alix.toml")).unwrap();
    assert!(manifest.contains("title = \"T\""), "{manifest}");
    assert!(manifest.contains("[defaults]"), "headers stay uncommented");
    assert!(
        manifest.contains("# review = \"scheduled\""),
        "the [defaults] sample advertises the current scheduling key: {manifest}"
    );
    let local = std::fs::read_to_string(ws.join("alix.local.toml")).unwrap();
    assert!(local.contains("[review]"), "headers stay uncommented");
    assert!(local.contains("never shared"), "{local}");
    assert!(ws.join("decks").is_dir());
    assert!(ws.join("assets").is_dir());
}

#[test]
fn workspace_deadline_shows_sets_and_clears() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "title = \"Ws\"\n").unwrap();
    std::fs::write(
        ws.join("decks/cards.md"),
        "---\nformat-version: 1\nid: \"deck-cards\"\n---\n## Q?\nA\n",
    )
    .unwrap();

    let out = alix_for(&ws, &["workspace", "deadline", ws.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("no deadline"),
        "stdout: {}",
        stdout(&out)
    );

    let out = alix_for(
        &ws,
        &["workspace", "deadline", ws.to_str().unwrap(), "2099-01-02"],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        std::fs::read_to_string(ws.join("alix.local.toml"))
            .unwrap()
            .contains("2099-01-02")
    );

    let out = alix_for(&ws, &["workspace", "deadline", ws.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let show_output = stdout(&out);
    assert!(show_output.contains("2099-01-02"), "stdout: {show_output}");
    assert!(show_output.contains("days"), "stdout: {show_output}");

    let out = alix_for(
        &ws,
        &["workspace", "deadline", ws.to_str().unwrap(), "clear"],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        !std::fs::read_to_string(ws.join("alix.local.toml"))
            .unwrap()
            .contains("deadline")
    );

    let out = alix_for(
        &ws,
        &["workspace", "deadline", ws.to_str().unwrap(), "not-a-date"],
    );
    assert!(!out.status.success(), "stderr: {}", stderr(&out));
}

#[test]
fn workspace_deadline_labels_today_and_past_day_boundaries_exactly() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "title = \"Ws\"\n").unwrap();
    let today = alix::time::local_date(alix::time::now_ms());
    let yesterday = today.pred_opt().unwrap();

    for (date, expected) in [(yesterday, "(was due 1 day ago)"), (today, "(0 days left)")] {
        let date = date.format("%Y-%m-%d").to_string();
        let set = alix_for(&ws, &["workspace", "deadline", ws.to_str().unwrap(), &date]);
        assert!(set.status.success(), "{date}: {}", stderr(&set));

        let show = alix_for(&ws, &["workspace", "deadline", ws.to_str().unwrap()]);
        assert!(show.status.success(), "{date}: {}", stderr(&show));
        assert!(
            stdout(&show).contains(expected),
            "{date}: expected {expected:?}, stdout: {}",
            stdout(&show)
        );
    }
}

#[test]
fn workspace_deadline_rejects_a_non_workspace_folder() {
    let dir = TempDir::new().unwrap();
    let empty_dir = dir.path().join("empty");
    std::fs::create_dir(&empty_dir).unwrap();

    let out = alix_for(
        dir.path(),
        &["workspace", "deadline", empty_dir.to_str().unwrap()],
    );
    assert!(!out.status.success(), "stderr: {}", stderr(&out));
    let err = stderr(&out);
    assert!(
        err.contains("not a workspace")
            || err.contains("not a decks folder")
            || err.contains("not a workspace or decks folder"),
        "stderr should mention neither workspace nor decks folder: {err}"
    );
}

#[test]
fn workspace_deadline_rejects_a_decks_folder_without_a_manifest() {
    // Deadline keys apply only inside a real workspace (manifest present);
    // a plain decks folder is rejected and pointed at the upgrade path.
    let dir = TempDir::new().unwrap();
    let plain = dir.path().join("plain");
    std::fs::create_dir(&plain).unwrap();
    write(&plain, "cards.md", "## Q?\nA\n");

    let out = alix_for(
        dir.path(),
        &["workspace", "deadline", plain.to_str().unwrap()],
    );
    assert!(!out.status.success(), "stderr: {}", stderr(&out));
    let err = stderr(&out);
    assert!(err.contains("workspace init"), "stderr: {err}");
}

#[test]
fn stats_on_a_folder_reports_every_deck_inside() {
    let dir = TempDir::new().unwrap();
    write(
        dir.path(),
        "alpha.md",
        "---\nformat-version: 1\nid: deck-alpha\n---\n## a?\na\n<!-- id: card-a1 -->\n",
    );
    write(
        dir.path(),
        "beta.md",
        "---\nformat-version: 1\nid: deck-beta\n---\n## b?\nb\n<!-- id: card-b1 -->\n",
    );
    let out = alix_for(dir.path(), &["stats", dir.path().to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("alpha"), "stdout: {text}");
    assert!(text.contains("beta"), "stdout: {text}");
}

#[test]
fn folder_progress_commands_reach_decks_inside_nested_workspaces() {
    let dir = TempDir::new().unwrap();
    let loose = write(
        dir.path(),
        "loose.md",
        "---\nformat-version: 1\nid: deck-loose\ntitle: Loose\n---\n## loose question\nloose answer\n<!-- id: card-loose -->\n",
    );
    let workspace = dir.path().join("course");
    let members = workspace.join("decks");
    std::fs::create_dir_all(&members).unwrap();
    std::fs::write(workspace.join("alix.toml"), "title = \"Course\"\n").unwrap();
    let nested = write(
        &members,
        "nested.md",
        "---\nformat-version: 1\nid: deck-nested\ntitle: Nested\n---\n## nested question\nnested answer\n<!-- id: card-nested -->\n",
    );
    for (deck, card) in [(&loose, "card-loose"), (&nested, "card-nested")] {
        let mut store = deck_store(deck);
        store.get_or_insert(card);
        store.save().unwrap();
    }

    let stats = alix_for(dir.path(), &["stats", dir.path().to_str().unwrap()]);
    let list = alix_for(dir.path(), &["list", dir.path().to_str().unwrap()]);
    let reset = alix_for(
        dir.path(),
        &["reset", dir.path().to_str().unwrap(), "--yes"],
    );
    let loose_progress = deck_store(&loose).len();
    let nested_progress = deck_store(&nested).len();
    let mut failures = Vec::new();
    if !stats.status.success() || !stdout(&stats).contains("Nested") {
        failures.push(format!(
            "stats omitted nested deck: stdout={} stderr={}",
            stdout(&stats),
            stderr(&stats)
        ));
    }
    if !list.status.success() || !stdout(&list).contains("Nested") {
        failures.push(format!(
            "list omitted nested deck: stdout={} stderr={}",
            stdout(&list),
            stderr(&list)
        ));
    }
    if !reset.status.success()
        || !stdout(&reset).contains("Reset 2 card(s).")
        || loose_progress != 0
        || nested_progress != 0
    {
        failures.push(format!(
            "reset left loose={loose_progress}, nested={nested_progress} progress rows: stdout={} stderr={}",
            stdout(&reset),
            stderr(&reset)
        ));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn reset_on_a_workspace_clears_every_member_in_its_own_store() {
    // A workspace target expands to its member decks and hits the workspace's
    // own per-deck progress documents, including the mastered flag.
    let dir = TempDir::new().unwrap();
    let ws = dir.path().join("eng");
    let members = ws.join("decks");
    std::fs::create_dir_all(&members).unwrap();
    std::fs::write(ws.join("alix.toml"), "title = \"Eng\"\n").unwrap();
    let a = write(
        &members,
        "a.md",
        "---\nformat-version: 1\nid: deck-decka\n---\n## qa\nans-a\n<!-- id: card-qa1 -->\n",
    );
    let b = write(
        &members,
        "b.md",
        "---\nformat-version: 1\nid: deck-deckb\n---\n## qb\nans-b\n<!-- id: card-qb1 -->\n",
    );
    let mut store = decks_store(&[&a, &b]);
    for deck in [&a, &b] {
        let cards = alix::parser::parse_str(
            Path::new(deck).file_name().unwrap().to_str().unwrap(),
            &std::fs::read_to_string(deck).unwrap(),
        )
        .unwrap();
        store.get_or_insert(&cards[0].id().unwrap());
    }
    store.set_deck_passed("deck-decka", 0, &alix::store::ExamStamp::default());
    store.save().unwrap();

    let out = alix_for(&ws, &["reset", ws.to_str().unwrap(), "--yes"]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("Reset 2 card(s)."),
        "one card in each member is counted: {}",
        stdout(&out)
    );
    assert!(
        !stdout(&out).contains("unreadable"),
        "nothing unreadable, nothing reported removed: {}",
        stdout(&out)
    );

    let reloaded = decks_store(&[&a, &b]);
    assert_eq!(0, reloaded.len(), "member card progress should be gone");
    assert!(
        !reloaded.deck_passed("deck-decka"),
        "the mastered flag should be cleared"
    );
}

#[test]
fn reset_exam_clears_exam_state_only_and_lists_never_examined_dependents() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("alix.toml"), "").unwrap();
    let members = dir.path().join("decks");
    std::fs::create_dir_all(&members).unwrap();
    let a = write(
        &members,
        "a.md",
        "---\nformat-version: 1\nid: deck-exa\ntitle: Alpha\n---\n## qa\nans-a\n<!-- id: card-exa1 -->\n",
    );
    let b = write(
        &members,
        "b.md",
        "---\nformat-version: 1\nid: deck-exb\ntitle: Beta\nrequires: a\n---\n## qb\nans-b\n<!-- id: card-exb1 -->\n",
    );
    for deck in [&a, &b] {
        let live = dir.path().join("live");
        std::fs::create_dir_all(&live).unwrap();
        let file = live.join(format!(
            "{}.txt",
            Path::new(deck).file_stem().unwrap().to_str().unwrap()
        ));
        std::fs::write(&file, deck.as_bytes()).unwrap();
        alix::sources::commands::add(
            alix::sources::commands::AddRequest {
                deck: Path::new(deck),
                files: vec![file],
                root: Some(("live".to_string(), live)),
                key: None,
                topics: Vec::new(),
            },
            &alix::config::ExamConfig::default(),
        )
        .unwrap();
    }
    let mut store = decks_store(&[&a, &b]);
    store.get_or_insert("card-exa1").total_reviews = 3;
    record_topic_result(&mut store, "deck-exa", "deck-exa", true);
    store.set_deck_passed("deck-exa", 1, &alix::store::ExamStamp::default());
    store.save().unwrap();

    let refused = alix_for(
        dir.path(),
        &["reset", &a, "--exam", "--card", "qa", "--yes"],
    );
    assert!(!refused.status.success(), "--exam with --card is refused");

    let out = alix_for(dir.path(), &["reset", &a, "--exam", "--yes"]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("These decks' exams will lock: Beta"),
        "the never-examined dependent is named: {}",
        stdout(&out)
    );

    let reloaded = decks_store(&[&a, &b]);
    assert!(
        !reloaded.deck_passed("deck-exa"),
        "the passed instant is cleared"
    );
    let card = reloaded.get("card-exa1").expect("drilling progress kept");
    assert_eq!(
        None,
        reloaded.topic_result("deck-exa", "deck-exa"),
        "the topic's exam record is cleared"
    );
    assert_eq!(3, card.total_reviews, "drilling progress kept");
}

#[test]
fn reset_exam_all_reaches_decks_inside_configured_workspaces() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("root");
    let ws = root.join("ws");
    let members = ws.join("decks");
    std::fs::create_dir_all(&members).unwrap();
    std::fs::write(ws.join("alix.toml"), "title = \"W\"\n").unwrap();
    let deck = write(
        &members,
        "a.md",
        "---\nformat-version: 1\nid: deck-a\n---\n\
         ## q\na\n<!-- id: card-a -->\n",
    );
    let mut store = decks_store(&[&deck]);
    store.get_or_insert("card-a");
    record_topic_result(&mut store, "deck-a", "deck-a", true);
    store.set_deck_passed("deck-a", 1, &alix::store::ExamStamp::default());
    store.save().unwrap();

    let out = alix_for(&root, &["reset", "--exam", "--all", "--yes"]);

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let reloaded = decks_store(&[&deck]);
    assert!(!reloaded.deck_passed("deck-a"));
    assert_eq!(None, reloaded.topic_result("deck-a", "deck-a"));
}

#[test]
fn reset_exam_all_reaches_decks_inside_plain_folders() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("root");
    let folder = root.join("folder");
    std::fs::create_dir_all(&folder).unwrap();
    let deck = write(
        &folder,
        "a.md",
        "---\nformat-version: 1\nid: deck-a\n---\n\
         ## q\na\n<!-- id: card-a -->\n",
    );
    let mut store = decks_store(&[&deck]);
    store.get_or_insert("card-a");
    record_topic_result(&mut store, "deck-a", "deck-a", true);
    store.set_deck_passed("deck-a", 1, &alix::store::ExamStamp::default());
    store.save().unwrap();

    let out = alix_for(&root, &["reset", "--exam", "--all", "--yes"]);

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let reloaded = decks_store(&[&deck]);
    assert!(!reloaded.deck_passed("deck-a"));
    assert_eq!(None, reloaded.topic_result("deck-a", "deck-a"));
}

#[cfg(unix)]
#[test]
fn reset_exam_all_does_not_follow_directory_symlinks_outside_configured_root() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("root");
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let deck = write(
        &outside,
        "a.md",
        "---\nformat-version: 1\nid: deck-a\n---\n\
         ## q\na\n<!-- id: card-a -->\n",
    );
    std::os::unix::fs::symlink(&outside, root.join("linked-outside")).unwrap();
    let mut store = decks_store(&[&deck]);
    store.get_or_insert("card-a");
    record_topic_result(&mut store, "deck-a", "deck-a", true);
    store.set_deck_passed("deck-a", 1, &alix::store::ExamStamp::default());
    store.save().unwrap();

    let out = alix_for(&root, &["reset", "--exam", "--all", "--yes"]);

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let reloaded = decks_store(&[&deck]);
    assert!(
        reloaded.deck_passed("deck-a"),
        "a deck outside the configured root must not be reset through a directory symlink"
    );
    assert!(
        reloaded.topic_result("deck-a", "deck-a").is_some(),
        "outside exam records must remain untouched"
    );
}

#[test]
fn a_target_reset_ignores_an_unreadable_default_store() {
    // The profile root's store is NOT the target's store: a garbage
    // progress document there must not gate resetting a workspace that
    // carries its own store.
    let dir = TempDir::new().unwrap();
    let global = dir.path().join("global");
    std::fs::create_dir_all(global.join(".alix/progress")).unwrap();
    std::fs::write(global.join(".alix/progress/deck-junk.json"), "{ not json").unwrap();
    let ws = dir.path().join("ws");
    let members = ws.join("decks");
    std::fs::create_dir_all(&members).unwrap();
    std::fs::write(ws.join("alix.toml"), "title = \"W\"\n").unwrap();
    let a = write(
        &members,
        "a.md",
        "---\nformat-version: 1\nid: deck-decka\n---\n## qa\nans-a\n<!-- id: card-qa1 -->\n",
    );
    let mut store = decks_store(&[&a]);
    let cards = alix::parser::parse_str("a.md", &std::fs::read_to_string(&a).unwrap()).unwrap();
    store.get_or_insert(&cards[0].id().unwrap());
    store.save().unwrap();

    let out = alix_for(dir.path(), &["reset", ws.to_str().unwrap(), "--yes"]);
    assert!(
        out.status.success(),
        "an unrelated store's health must not gate a workspace reset; stderr: {}",
        stderr(&out)
    );
    assert_eq!(
        0,
        decks_store(&[&a]).len(),
        "the workspace's own store resets"
    );
}

#[test]
fn a_corrupt_progress_document_cannot_block_its_own_reset() {
    // Reset discards progress; a progress document that fails to read is
    // exactly what reset exists to remove, so it must not block the command.
    let dir = TempDir::new().unwrap();
    let ws = dir.path().join("ws");
    let members = ws.join("decks");
    std::fs::create_dir_all(&members).unwrap();
    std::fs::write(ws.join("alix.toml"), "title = \"W\"\n").unwrap();
    let a = write(
        &members,
        "a.md",
        "---\nformat-version: 1\nid: deck-decka\n---\n## qa\nans-a\n<!-- id: card-qa1 -->\n",
    );
    let b = write(
        &members,
        "b.md",
        "---\nformat-version: 1\nid: deck-deckb\n---\n## qb\nans-b\n<!-- id: card-qb1 -->\n",
    );
    let mut store = decks_store(&[&a]);
    let cards = alix::parser::parse_str("a.md", &std::fs::read_to_string(&a).unwrap()).unwrap();
    store.get_or_insert(&cards[0].id().unwrap());
    store.save().unwrap();
    let garbage = ws.join(".alix/progress/deck-deckb.json");
    std::fs::write(&garbage, "{ not json").unwrap();

    let out = alix_for(dir.path(), &["reset", ws.to_str().unwrap(), "--yes"]);
    assert!(
        out.status.success(),
        "a member's unreadable progress must not block the workspace reset; stderr: {}",
        stderr(&out)
    );
    assert!(
        !garbage.exists(),
        "reset removes the unreadable target document"
    );
    assert_eq!(
        0,
        decks_store(&[&a]).len(),
        "the readable member resets surgically"
    );
    let _ = b;
}

#[test]
fn a_corrupt_sibling_outside_the_target_is_never_parsed_or_touched() {
    // A single-deck target opens only its own document; a garbage sibling
    // in the same store stays unread AND unremoved.
    let dir = TempDir::new().unwrap();
    let ws = dir.path().join("ws");
    let members = ws.join("decks");
    std::fs::create_dir_all(&members).unwrap();
    std::fs::write(ws.join("alix.toml"), "title = \"W\"\n").unwrap();
    let a = write(
        &members,
        "a.md",
        "---\nformat-version: 1\nid: deck-decka\n---\n## qa\nans-a\n<!-- id: card-qa1 -->\n",
    );
    let mut store = decks_store(&[&a]);
    let cards = alix::parser::parse_str("a.md", &std::fs::read_to_string(&a).unwrap()).unwrap();
    store.get_or_insert(&cards[0].id().unwrap());
    store.save().unwrap();
    let sibling = ws.join(".alix/progress/deck-unrelated.json");
    std::fs::write(&sibling, "{ not json").unwrap();

    let out = alix_for(dir.path(), &["reset", &a, "--yes"]);
    assert!(
        out.status.success(),
        "a sibling outside the target must never gate the reset; stderr: {}",
        stderr(&out)
    );
    assert_eq!(
        "{ not json",
        std::fs::read_to_string(&sibling).unwrap(),
        "the sibling document is untouched"
    );
    assert_eq!(0, decks_store(&[&a]).len(), "the target resets");
}

#[test]
fn unrelated_damage_never_changes_a_targeted_commands_outcome() {
    // The excess-footprint law: a command given an
    // explicit target must not couple to the health of any store outside
    // that target. Every row runs its command against self-contained
    // workspaces while the CONFIGURED decks folder's store holds a garbage
    // progress document; the row must succeed and print its marker. A new
    // targeted command means a new row. Excluded, with the law's own
    // reasons: `generate` and `deck augment` (the AI backend is the
    // outcome), wormhole `share`/`receive` (the transport is the outcome;
    // their local `--zip` forms ARE rows), `profile` (its target IS the
    // global registry), the bare launcher (interactive server), and
    // `workspace update` without `--discard` (staging is AI-backed).
    type Setup = fn(&Path, &str, &str, &str) -> Vec<Vec<String>>;
    type Args = fn(&str, &str, &str, &str) -> Vec<String>;
    fn no_setup(_: &Path, _: &str, _: &str, _: &str) -> Vec<Vec<String>> {
        Vec::new()
    }
    let rows: &[(&str, Setup, Args, &str)] = &[
        (
            "stats",
            no_setup,
            |_, member, _, _| vec!["stats".into(), member.into()],
            "state:",
        ),
        (
            "list",
            no_setup,
            |_, member, _, _| vec!["list".into(), member.into()],
            "qa",
        ),
        (
            "reset",
            no_setup,
            |ws, _, _, _| vec!["reset".into(), ws.into(), "--yes".into()],
            "Reset",
        ),
        (
            "doctor",
            no_setup,
            |ws, _, _, _| vec!["doctor".into(), ws.into()],
            "decks",
        ),
        (
            "deck-init",
            no_setup,
            |_, _, fresh, _| vec!["deck".into(), "init".into(), fresh.into()],
            "Initialized",
        ),
        (
            "deck-remove",
            no_setup,
            |_, member, _, _| {
                vec![
                    "deck".into(),
                    "remove".into(),
                    member.into(),
                    "--yes".into(),
                ]
            },
            "Removed",
        ),
        (
            "deck-copy",
            no_setup,
            |_, member, _, ws2| vec!["deck".into(), "copy".into(), member.into(), ws2.into()],
            "Copied",
        ),
        (
            "deck-move",
            no_setup,
            |_, member, _, ws2| {
                vec![
                    "deck".into(),
                    "move".into(),
                    member.into(),
                    ws2.into(),
                    "-y".into(),
                ]
            },
            "Moved",
        ),
        (
            "deck-import",
            |dir, _, _, _| {
                std::fs::write(dir.join("cards.tsv"), "front-a\tback-a\n").unwrap();
                Vec::new()
            },
            |_, _, _, ws2| {
                vec![
                    "deck".into(),
                    "import".into(),
                    "cards.tsv".into(),
                    "--workspace".into(),
                    ws2.into(),
                ]
            },
            "Imported",
        ),
        (
            "deck-restore",
            |_, ws, _, _| {
                let member = Path::new(ws).join("decks").join("a.md");
                std::fs::copy(&member, member.with_extension("md.bak")).unwrap();
                Vec::new()
            },
            |_, member, _, _| vec!["deck".into(), "restore".into(), member.into()],
            "Restored",
        ),
        (
            "workspace-update-discard",
            no_setup,
            |ws, _, _, _| {
                vec![
                    "workspace".into(),
                    "update".into(),
                    ws.into(),
                    "--discard".into(),
                ]
            },
            "No staged workspace update",
        ),
        (
            "workspace-deadline",
            no_setup,
            |ws, _, _, _| vec!["workspace".into(), "deadline".into(), ws.into()],
            "no deadline",
        ),
        (
            "workspace-init",
            no_setup,
            |_, _, fresh, _| {
                vec![
                    "workspace".into(),
                    "init".into(),
                    format!("{fresh}-ws"),
                    "--title".into(),
                    "T".into(),
                ]
            },
            "Initialized",
        ),
        (
            "share-zip",
            no_setup,
            |ws, _, _, _| vec!["share".into(), ws.into(), "--zip".into()],
            "Wrote ws.zip",
        ),
        (
            "receive-zip",
            |_, ws, _, _| {
                let member = Path::new(ws).join("decks").join("a.md");
                vec![vec![
                    "share".into(),
                    member.to_str().unwrap().into(),
                    "--zip".into(),
                ]]
            },
            |_, _, _, ws2| {
                vec![
                    "receive".into(),
                    "a.zip".into(),
                    "--workspace".into(),
                    ws2.into(),
                ]
            },
            "Received",
        ),
    ];
    for (name, setup, build, marker) in rows {
        let dir = TempDir::new().unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir_all(test_config_dir(&home)).unwrap();
        let global = dir.path().join("global");
        std::fs::create_dir_all(global.join(".alix/progress")).unwrap();
        std::fs::write(global.join(".alix/progress/deck-junk.json"), "{ not json").unwrap();
        add_profile(&home, "main", dir.path());
        let ws = dir.path().join("ws");
        let members = ws.join("decks");
        std::fs::create_dir_all(&members).unwrap();
        std::fs::write(ws.join("alix.toml"), "title = \"W\"\n").unwrap();
        let member = write(
            &members,
            "a.md",
            "---\nformat-version: 1\nid: deck-decka\n---\n## qa\nans-a\n<!-- id: card-qa1 -->\n",
        );
        let mut store = decks_store(&[&member]);
        let cards =
            alix::parser::parse_str("a.md", &std::fs::read_to_string(&member).unwrap()).unwrap();
        store.get_or_insert(&cards[0].id().unwrap());
        store.save().unwrap();
        let fresh = write(&members, "u.md", "## qu\nans-u\n");
        let ws2 = dir.path().join("ws2");
        std::fs::create_dir_all(ws2.join("decks")).unwrap();
        std::fs::write(ws2.join("alix.toml"), "title = \"W2\"\n").unwrap();

        for pre in setup(
            dir.path(),
            ws.to_str().unwrap(),
            &fresh,
            ws2.to_str().unwrap(),
        ) {
            let refs: Vec<&str> = pre.iter().map(String::as_str).collect();
            let out = alix_in(dir.path(), &home, &refs);
            assert!(
                out.status.success(),
                "row `{name}` setup {refs:?} failed; stderr: {}",
                stderr(&out)
            );
        }

        let args = build(ws.to_str().unwrap(), &member, &fresh, ws2.to_str().unwrap());
        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let out = alix_in(dir.path(), &home, &arg_refs);
        assert!(
            out.status.success(),
            "row `{name}`: unrelated damage changed the outcome; stderr: {}",
            stderr(&out)
        );
        assert!(
            stdout(&out).contains(marker),
            "row `{name}`: expected marker {marker:?} in stdout: {}",
            stdout(&out)
        );
    }
}

#[test]
fn stats_reports_a_fresh_deck_against_an_empty_store() {
    let dir = TempDir::new().unwrap();
    let deck = write(dir.path(), "math.md", VALID_DECK);
    let out = alix_for(dir.path(), &["stats", &deck]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("not started"),
        "stdout: {}",
        stdout(&out)
    );
    assert!(
        !stdout(&out).contains("reviews:"),
        "an empty review total must not print a percentage: {}",
        stdout(&out)
    );
}

#[test]
fn stats_aggregates_authored_and_personal_due_windows_and_review_totals() {
    let dir = TempDir::new().unwrap();
    let deck_text = "---\nformat-version: 1\nid: deck-statsall\n---\n\
## Q1\nA1\n<!-- id: card-stats1 -->\n\n\
## Q2\nA2\n<!-- id: card-stats2 -->\n\n\
## Q3\nA3\n<!-- id: card-stats3 -->\n\n\
## Q4\nA4\n<!-- id: card-stats4 -->\n";
    let deck = write(dir.path(), "all-stats.md", deck_text);
    let parsed = alix::deck::Deck::load(&deck).unwrap();
    let mut store = deck_store(&deck);
    let now = alix::time::now_ms();
    let due_times = [
        now.saturating_sub(1_000),
        now + 6 * 60 * 60 * 1_000,
        now + 12 * 60 * 60 * 1_000,
        now + 48 * 60 * 60 * 1_000,
    ];
    let review_totals = [(2, 1), (3, 2), (1, 0), (4, 4)];
    for ((card, due_ms), (reviews, passes)) in parsed.cards.iter().zip(due_times).zip(review_totals)
    {
        let state = store.get_or_insert(&card.id().unwrap());
        state.recall = Some(alix::store::FsrsState {
            state: 2,
            due_ms,
            scheduled_days: 1,
            ..Default::default()
        });
        state.total_reviews = reviews;
        state.total_passes = passes;
    }

    for (id, due_ms) in [
        ("card-personalnow", now.saturating_sub(1_000)),
        ("card-personalsoon", now + 6 * 60 * 60 * 1_000),
    ] {
        alix::personal::append_cards(
            Path::new(&deck),
            "deck-statsall",
            &format!("## personal\nanswer\n<!-- topic: deck-statsall -->\n<!-- id: {id} -->\n"),
        )
        .unwrap();
        store.get_or_insert(id).recall = Some(alix::store::FsrsState {
            state: 2,
            due_ms,
            scheduled_days: 1,
            ..Default::default()
        });
    }
    store.save().unwrap();

    let out = alix_for(dir.path(), &["stats", &deck]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let result = stdout(&out);
    for exact in [
        "  state:   finished ✓",
        "  due:     2 now, 3 within 24h",
        "  due now (recall):      2",
        "  reviews: 10 total, 70% passed",
    ] {
        assert!(result.contains(exact), "missing {exact:?}: {result}");
    }
}

#[test]
fn stats_never_counts_an_introduced_or_walked_but_ungraded_card_as_due() {
    let dir = TempDir::new().unwrap();
    let deck_text = "---\nformat-version: 1\nid: deck-statsengaged\n---\n\
## Q1\nA1\n<!-- id: card-engaged1 -->\n\n\
## Q2\nA2\n<!-- id: card-engaged2 -->\n";
    let deck = write(dir.path(), "engaged-stats.md", deck_text);
    let parsed = alix::deck::Deck::load(&deck).unwrap();
    let mut store = deck_store(&deck);
    let ids: Vec<String> = parsed.cards.iter().map(|c| c.id().unwrap()).collect();
    store.get_or_insert(&ids[0]).introduced_ms = Some(0);
    store.get_or_insert(&ids[1]).walked_ms = Some(0);
    for (id, walked) in [("card-personalintro", false), ("card-personalwalk", true)] {
        alix::personal::append_cards(
            Path::new(&deck),
            "deck-statsengaged",
            &format!("## personal\nanswer\n<!-- topic: deck-statsengaged -->\n<!-- id: {id} -->\n"),
        )
        .unwrap();
        let state = store.get_or_insert(id);
        if walked {
            state.walked_ms = Some(0);
        } else {
            state.introduced_ms = Some(0);
        }
    }
    store.save().unwrap();

    let out = alix_for(dir.path(), &["stats", &deck]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let result = stdout(&out);
    for exact in [
        "  state:   in progress",
        "  due:     0 now, 0 within 24h",
        "  due now (recognize):   0",
        "  due now (recall):      0",
        "  due now (reconstruct): 0",
    ] {
        assert!(result.contains(exact), "missing {exact:?}: {result}");
    }
}

#[test]
fn stats_says_passed_for_a_pass_and_reserves_mastered_for_full_marks() {
    for (label, full_marks, expected) in [
        ("passed only", false, "  state:   passed ✓"),
        ("a full sitting at 100%", true, "  state:   mastered ✓"),
    ] {
        let dir = TempDir::new().unwrap();
        let deck = write(dir.path(), "math.md", VALID_DECK);
        let mut store = deck_store(&deck);
        let loaded = alix::deck::Deck::load(&deck).unwrap();
        let now = alix::time::now_ms();
        let stamp = alix::exam_status::sitting_start(&loaded, &store, now, None).stamp;
        if full_marks {
            let topics: Vec<alix::store::TopicRecord> =
                alix::exam_status::exam_topics(&loaded, None)
                    .into_iter()
                    .map(|topic| alix::store::TopicRecord {
                        topic_id: topic.topic_id,
                        fingerprint: topic.fingerprint,
                        pass: true,
                    })
                    .collect();
            let total = topics.len() as u32;
            let record = alix::store::SittingRecord {
                topics,
                full: true,
                pass: total,
                partial: 0,
                total,
            };
            store.record_exam_result(&loaded, &record, now, true, &stamp);
        } else {
            store.set_deck_passed("deck-mathdeck", now, &stamp);
        }
        store.save().unwrap();

        let out = alix_for(dir.path(), &["stats", &deck]);
        assert!(out.status.success(), "{label}: stderr: {}", stderr(&out));
        assert!(
            stdout(&out).contains(expected),
            "{label}: stdout: {}",
            stdout(&out)
        );
    }
}

#[test]
fn stats_says_material_changed_after_a_source_update() {
    let root = source_workspace();
    let home = TempDir::new().unwrap();
    add_profile_owning(home.path(), "main", root.path());
    let run = |args: &[&str]| alix_in(root.path(), home.path(), args);
    let deck_path = root.path().join("decks").join("d.md");
    let deck_arg = deck_path.to_str().unwrap().to_string();
    let live = root.path().join("live").join("a.rs");
    let root_arg = format!("sdk={}", root.path().join("live").display());
    let out = run(&[
        "deck",
        "source",
        "add",
        "decks/d.md",
        "live/a.rs",
        "--root",
        &root_arg,
        "--topic",
        "topic-alpha",
    ]);
    assert!(out.status.success(), "add: {}", stderr(&out));

    let deck = alix::deck::Deck::load(&deck_path).unwrap();
    let mut store = deck_store(&deck_arg);
    let now = alix::time::now_ms();
    let stamp = alix::exam_status::sitting_start(&deck, &store, now, None).stamp;
    store.set_deck_passed("deck-sourced", now, &stamp);
    store.save().unwrap();

    let out = run(&["stats", &deck_arg]);
    assert!(out.status.success(), "control: {}", stderr(&out));
    assert!(
        stdout(&out).contains("  state:   passed ✓"),
        "control: frozen sources keep the plain glyph: {}",
        stdout(&out)
    );

    let id = alix::sources::source_id(b"fn main() {}\n");
    std::fs::write(&live, "fn main() { println!(); }\n").unwrap();
    let out = run(&[
        "deck",
        "source",
        "update",
        "decks/d.md",
        &id[..12],
        live.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "update: {}", stderr(&out));

    let out = run(&["stats", &deck_arg]);
    assert!(out.status.success(), "after update: {}", stderr(&out));
    assert!(
        stdout(&out).contains("  state:   passed (sources changed)"),
        "after update: {}",
        stdout(&out)
    );
}

#[test]
fn stats_says_sources_changed_once_the_material_a_pass_was_earned_on_changes() {
    let dir = TempDir::new().unwrap();
    let deck = write(dir.path(), "math.md", VALID_DECK);
    let mut store = deck_store(&deck);
    let loaded = alix::deck::Deck::load(&deck).unwrap();
    let now = alix::time::now_ms();
    let stamp = alix::exam_status::sitting_start(&loaded, &store, now, None).stamp;
    store.set_deck_passed("deck-mathdeck", now, &stamp);
    store.save().unwrap();

    let out = alix_for(dir.path(), &["stats", &deck]);
    assert!(out.status.success(), "control: stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("  state:   passed ✓"),
        "control: unchanged material keeps the plain glyph: {}",
        stdout(&out)
    );

    let mut text = std::fs::read_to_string(&deck).unwrap();
    text.push_str("\n## a card added later\nanswer\n<!-- id: card-added1 -->\n");
    std::fs::write(&deck, text).unwrap();

    let out = alix_for(dir.path(), &["stats", &deck]);
    assert!(out.status.success(), "changed: stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("  state:   passed (sources changed)"),
        "changed: stdout: {}",
        stdout(&out)
    );
}

#[test]
fn reset_all_clears_a_seeded_store() {
    let dir = TempDir::new().unwrap();
    let deck = write(dir.path(), "math.md", VALID_DECK);
    let mut store = deck_store(&deck);
    store.get_or_insert("card-math1");
    store.save().unwrap();
    let out = alix_for(dir.path(), &["reset", "--all", "--yes"]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("Reset 1 card(s)."),
        "stdout: {}",
        stdout(&out)
    );
    let reloaded = deck_store(&deck);
    assert!(reloaded.get("card-math1").is_none());
}

#[cfg(target_os = "linux")]
#[test]
fn reset_all_declined_in_a_terminal_preserves_the_seeded_store() {
    use std::{io::Write, os::unix::fs::PermissionsExt, process::Stdio};

    let dir = TempDir::new().unwrap();
    let deck = write(dir.path(), "math.md", VALID_DECK);
    let mut store = deck_store(&deck);
    store.get_or_insert("card-math1");
    store.save().unwrap();
    install_profile_fixture(dir.path(), "main", dir.path(), "");

    let runner = dir.path().join("reset.sh");
    std::fs::write(&runner, "#!/bin/sh\nexec \"$ALIX_BIN\" reset --all\n").unwrap();
    std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o755)).unwrap();

    let mut child = Command::new("script")
        .args(["-q", "-e", "-c", "\"$ALIX_RUNNER\"", "/dev/null"])
        .env("ALIX_RUNNER", &runner)
        .env("ALIX_BIN", env!("CARGO_BIN_EXE_alix"))
        .env("HOME", dir.path())
        .env("XDG_CONFIG_HOME", dir.path())
        .env("XDG_DATA_HOME", dir.path())
        .env("XDG_STATE_HOME", dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"no\n").unwrap();
    let out = child.wait_with_output().unwrap();

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("Cancelled."),
        "a declined reset must report cancellation: {}",
        stdout(&out)
    );
    assert!(
        deck_store(&deck).get("card-math1").is_some(),
        "a declined reset removed the stored card"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_declined_reset_keeps_the_unreadable_document_it_would_have_removed() {
    use std::{io::Write, os::unix::fs::PermissionsExt, process::Stdio};

    let dir = TempDir::new().unwrap();
    let ws = dir.path().join("ws");
    let members = ws.join("decks");
    std::fs::create_dir_all(&members).unwrap();
    std::fs::write(ws.join("alix.toml"), "title = \"W\"\n").unwrap();
    let a = write(
        &members,
        "a.md",
        "---\nformat-version: 1\nid: deck-decka\n---\n## qa\nans-a\n<!-- id: card-qa1 -->\n",
    );
    let mut store = decks_store(&[&a]);
    let cards = alix::parser::parse_str("a.md", &std::fs::read_to_string(&a).unwrap()).unwrap();
    store.get_or_insert(&cards[0].id().unwrap());
    store.save().unwrap();
    let b = write(
        &members,
        "b.md",
        "---\nformat-version: 1\nid: deck-deckb\n---\n## qb\nans-b\n<!-- id: card-qb1 -->\n",
    );
    let garbage = ws.join(".alix/progress/deck-deckb.json");
    std::fs::write(&garbage, "{ not json").unwrap();
    install_profile_fixture(dir.path(), "main", dir.path(), "");

    let runner = dir.path().join("reset.sh");
    std::fs::write(
        &runner,
        "#!/bin/sh\nexec \"$ALIX_BIN\" reset \"$ALIX_TARGET\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o755)).unwrap();

    let mut child = Command::new("script")
        .args(["-q", "-e", "-c", "\"$ALIX_RUNNER\"", "/dev/null"])
        .env("ALIX_RUNNER", &runner)
        .env("ALIX_BIN", env!("CARGO_BIN_EXE_alix"))
        .env("ALIX_TARGET", &ws)
        .env("HOME", dir.path())
        .env("XDG_CONFIG_HOME", dir.path())
        .env("XDG_DATA_HOME", dir.path())
        .env("XDG_STATE_HOME", dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"no\n").unwrap();
    let out = child.wait_with_output().unwrap();

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("1 unreadable progress document"),
        "the prompt must disclose the removal it asks to confirm: {}",
        stdout(&out)
    );
    assert!(
        stdout(&out).contains("Cancelled."),
        "a declined reset must report cancellation: {}",
        stdout(&out)
    );
    assert!(
        garbage.exists(),
        "a declined reset must not remove the unreadable document"
    );
    assert!(
        decks_store(&[&a]).get(&cards[0].id().unwrap()).is_some(),
        "a declined reset must leave the readable member untouched"
    );
    let _ = b;
}

#[cfg(target_os = "linux")]
#[test]
fn a_failed_unreadable_document_removal_does_not_partially_reset_readable_members() {
    use std::{
        io::{Read, Write},
        os::unix::fs::PermissionsExt,
        process::Stdio,
    };

    let dir = TempDir::new().unwrap();
    let ws = dir.path().join("ws");
    let members = ws.join("decks");
    std::fs::create_dir_all(&members).unwrap();
    std::fs::write(ws.join("alix.toml"), "title = \"W\"\n").unwrap();
    let a = write(
        &members,
        "a.md",
        "---\nformat-version: 1\nid: deck-decka\n---\n## qa\nans-a\n<!-- id: card-qa1 -->\n",
    );
    let cards = alix::parser::parse_str("a.md", &std::fs::read_to_string(&a).unwrap()).unwrap();
    let card_id = cards[0].id().unwrap();
    let mut store = decks_store(&[&a]);
    store.get_or_insert(&card_id);
    store.save().unwrap();
    let b = write(
        &members,
        "b.md",
        "---\nformat-version: 1\nid: deck-deckb\n---\n## qb\nans-b\n<!-- id: card-qb1 -->\n",
    );
    let garbage = ws.join(".alix/progress/deck-deckb.json");
    std::fs::write(&garbage, "{ not json").unwrap();
    install_profile_fixture(dir.path(), "main", dir.path(), "");

    let runner = dir.path().join("reset.sh");
    std::fs::write(
        &runner,
        "#!/bin/sh\nexec \"$ALIX_BIN\" reset \"$ALIX_TARGET\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o755)).unwrap();

    let mut child = Command::new("script")
        .args(["-q", "-e", "-c", "\"$ALIX_RUNNER\"", "/dev/null"])
        .env("ALIX_RUNNER", &runner)
        .env("ALIX_BIN", env!("CARGO_BIN_EXE_alix"))
        .env("ALIX_TARGET", &ws)
        .env("HOME", dir.path())
        .env("XDG_CONFIG_HOME", dir.path())
        .env("XDG_DATA_HOME", dir.path())
        .env("XDG_STATE_HOME", dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut seen = Vec::new();
    let prompt = b"unreadable progress document";
    let mut byte = [0_u8; 1];
    while !seen.windows(prompt.len()).any(|window| window == prompt) {
        assert_eq!(
            1,
            stdout.read(&mut byte).unwrap(),
            "reset exited before prompting"
        );
        seen.push(byte[0]);
    }

    // Simulate a sync tool replacing the damaged path while the user is
    // reading the confirmation. remove_file must fail after confirmation.
    std::fs::remove_file(&garbage).unwrap();
    std::fs::create_dir(&garbage).unwrap();
    stdin.write_all(b"yes\n").unwrap();
    drop(stdin);
    stdout.read_to_end(&mut seen).unwrap();
    let status = child.wait().unwrap();

    assert!(
        !status.success(),
        "the forced removal failure must be reported"
    );
    assert!(
        decks_store(&[&a]).get(&card_id).is_some(),
        "a reset that reports failure must not have erased the readable member"
    );
    let _ = b;
}

/// Writes a minimal personal card into the sidecar beside `deck` and returns
/// its id. The literal `<!-- id: -->` token is derived from `deck_id`: identity
/// is the token, so two decks' sample cards must not share one.
fn sample_personal_card(deck: &str, deck_id: &str) -> String {
    let token: String = format!(
        "v{}",
        deck_id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase()
    );
    let block = format!("## front\nback\n<!-- id: card-{token} -->\n");
    let id = alix::parser::parse_str(deck_id, &block).unwrap()[0]
        .id()
        .unwrap();
    alix::personal::append_cards(
        Path::new(deck),
        deck_id,
        &block.replace("<!-- id:", &format!("<!-- topic: {deck_id} -->\n<!-- id:")),
    )
    .unwrap();
    id
}

#[test]
fn reset_all_clears_a_personal_only_store() {
    // A store holding ONLY a personal card's schedule must still be reset by
    // `--all`, and the personal file itself must survive: it is the user's.
    let dir = TempDir::new().unwrap();
    let deck = write(dir.path(), "math.md", VALID_DECK);
    let mut store = deck_store(&deck);
    let id = sample_personal_card(&deck, "math.md");
    store.get_or_insert(&id);
    store.save().unwrap();

    let out = alix_for(dir.path(), &["reset", "--all", "--yes"]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        !stdout(&out).contains("No stored progress"),
        "a personal-only store wrongly reported nothing to reset: {}",
        stdout(&out)
    );

    let reloaded = deck_store(&deck);
    assert!(reloaded.get(&id).is_none(), "the schedule was not cleared");
    assert!(
        alix::personal::sidecar_path(Path::new(&deck)).exists(),
        "a reset must never delete the personal file"
    );
}

#[test]
fn orphans_are_never_auto_pruned_and_reset_orphans_clears_them() {
    // Orphaned progress: a store key matching no live card, or a whole
    // progress document matching no live deck (a stripped id comment, a
    // hand-deleted deck), is evidence. A normal reset never sweeps it; only
    // the explicit `reset --orphans` does. A deck-level orphan is a
    // whole `progress/<id>.json` document (deck-level state is single-valued
    // per document, not a shared map), so a second real deck keeps
    // `reset --orphans` from collapsing to a single-document open that would
    // never see it.
    let dir = TempDir::new().unwrap();
    let deck = write(dir.path(), "math.md", VALID_DECK); // card id `math1`
    write(
        dir.path(),
        "other.md",
        "---\nformat-version: 1\nid: \"deck-otherdeck\"\n---\n## other\nb\n<!-- id: card-other1 -->\n",
    );
    let store_path = dir.path().to_path_buf();

    let mut store = deck_store(&deck);
    store.get_or_insert("card-math1"); // the live card
    store.get_or_insert("orphan1"); // an orphaned card key
    store.save().unwrap();
    // A hand-deleted deck's progress document: a deck_id with no matching
    // `.md` file, carrying non-empty deck-level state.
    let ghost = write_progress_document(&store_path, "deck-ghost", "ghost.md", "");
    let ghost_text = std::fs::read_to_string(&ghost).unwrap().replace(
        "\"cards\":{}",
        "\"cards\":{},\"deck\":{\"last_launch\":\"recall\"}",
    );
    std::fs::write(&ghost, ghost_text).unwrap();

    // A normal full-deck reset clears the live card but leaves the orphans,
    // proof they are never auto-pruned.
    let out = alix_for(dir.path(), &["reset", &deck, "--yes"]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let after = std::fs::read_to_string(store.path()).unwrap();
    assert!(
        !after.contains("card-math1"),
        "the live card should be reset: {after}"
    );
    assert!(
        after.contains("orphan1"),
        "the orphan card must survive: {after}"
    );
    assert!(
        std::fs::read_to_string(&ghost)
            .unwrap()
            .contains("last_launch"),
        "the orphaned deck's document must survive a normal reset"
    );

    // `reset --orphans` over the folder clears exactly the orphaned keys.
    let out = alix_for(
        dir.path(),
        &["reset", "--orphans", dir.path().to_str().unwrap(), "--yes"],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("Reset 2 orphaned key(s)."),
        "stdout: {}",
        stdout(&out)
    );
    let after = std::fs::read_to_string(store.path()).unwrap();
    assert!(
        !after.contains("orphan1"),
        "orphan card not cleared: {after}"
    );
    assert!(
        !std::fs::read_to_string(&ghost)
            .unwrap()
            .contains("last_launch"),
        "orphan deck document not cleared"
    );
}

#[test]
fn a_dormant_template_base_id_survives_reset_orphans() {
    // ADR 0034: a block that gains a `blank:` stops emitting its plain card,
    // but the base id keeps its history; the supported cleanup must not
    // judge it orphaned during the template interval.
    let dir = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "regions.md",
        "---\nformat-version: 1\nid: \"deck-regiondoc\"\n---\n## anatomy\nthe lunate is carpal\n<!-- blank: span hidden=\"lunate\" b:a1b2c3 -->\n<!-- id: card-parent1 -->\n",
    );
    let mut store = deck_store(&deck);
    store.get_or_insert("card-parent1"); // history from before the blank existed
    store.save().unwrap();

    let out = alix_for(
        dir.path(),
        &["reset", "--orphans", dir.path().to_str().unwrap(), "--yes"],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("No orphaned progress to reset."),
        "the dormant base id must stay in the known set: {}",
        stdout(&out)
    );
    let after = std::fs::read_to_string(store.path()).unwrap();
    assert!(
        after.contains("card-parent1"),
        "the base card's history was pruned: {after}"
    );
}

#[test]
fn ignored_cards_keep_every_preexisting_family_history_key_out_of_the_orphan_sweep() {
    let dir = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "ignored.md",
        "---\nformat-version: 1\nid: \"deck-ignoreddoc\"\ndirection: both\n---\n## retired\nanswer\n<!-- ignore -->\n<!-- id: card-twoway1 -->\n## cloze\nthe lunate is carpal\n<!-- ignore -->\n<!-- blank: span hidden=\"lunate\" b:a1b2c3 -->\n<!-- id: card-template1 -->\n",
    );
    let mut store = deck_store(&deck);
    store.get_or_insert("card-twoway1-r");
    store.get_or_insert("card-template1");
    store.save().unwrap();

    let out = alix_for(
        dir.path(),
        &["reset", "--orphans", dir.path().to_str().unwrap(), "--yes"],
    );

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let after = std::fs::read_to_string(store.path()).unwrap();
    assert!(
        after.contains("card-twoway1-r") && after.contains("card-template1"),
        "ignored family history was pruned: stdout={} store={after}",
        stdout(&out)
    );
    assert!(stdout(&out).contains("No orphaned progress to reset."));
}

#[test]
fn a_full_deck_reset_clears_dormant_template_base_history() {
    let dir = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "regions.md",
        "---\nformat-version: 1\nid: \"deck-regiondoc\"\n---\n## anatomy\nthe lunate is carpal\n<!-- blank: span hidden=\"lunate\" b:a1b2c3 -->\n<!-- id: card-parent1 -->\n",
    );
    let mut store = deck_store(&deck);
    store.get_or_insert("card-parent1");
    store.save().unwrap();

    let out = alix_for(
        dir.path(),
        &["reset", dir.path().to_str().unwrap(), "--yes"],
    );

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let after = std::fs::read_to_string(store.path()).unwrap();
    assert!(
        !after.contains("card-parent1"),
        "reset claimed to clear this deck but left its dormant base history: stdout={} store={after}",
        stdout(&out)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_dormant_only_deck_reset_prompt_counts_the_schedule_it_will_delete() {
    use std::{io::Write, os::unix::fs::PermissionsExt, process::Stdio};

    let dir = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "regions.md",
        "---\nformat-version: 1\nid: \"deck-regiondoc\"\n---\n## anatomy\nthe lunate is carpal\n<!-- blank: span hidden=\"lunate\" b:a1b2c3 -->\n<!-- id: card-parent1 -->\n",
    );
    let mut store = deck_store(&deck);
    store.get_or_insert("card-parent1");
    store.save().unwrap();
    install_profile_fixture(dir.path(), "main", dir.path(), "");

    let runner = dir.path().join("reset.sh");
    std::fs::write(
        &runner,
        "#!/bin/sh\nexec \"$ALIX_BIN\" reset \"$ALIX_DECK\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o755)).unwrap();

    let mut child = Command::new("script")
        .args(["-q", "-e", "-c", "\"$ALIX_RUNNER\"", "/dev/null"])
        .env("ALIX_RUNNER", &runner)
        .env("ALIX_BIN", env!("CARGO_BIN_EXE_alix"))
        .env("ALIX_DECK", &deck)
        .env("HOME", dir.path())
        .env("XDG_CONFIG_HOME", dir.path())
        .env("XDG_DATA_HOME", dir.path())
        .env("XDG_STATE_HOME", dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"no\n").unwrap();
    let out = child.wait_with_output().unwrap();

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("Reset progress for 1 card(s)"),
        "the confirmation must count the dormant schedule it will wipe: {}",
        stdout(&out)
    );
    assert!(
        deck_store(&deck).get("card-parent1").is_some(),
        "a declined reset removed the dormant schedule"
    );
}

#[test]
fn a_personal_templates_dormant_base_id_survives_reset_orphans() {
    let dir = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "regions.md",
        "---\nformat-version: 1\nid: \"deck-regiondoc\"\n---\n## ordinary\nanswer\n<!-- id: card-main1 -->\n",
    );
    write(
        dir.path(),
        "regions.local.md",
        "---\nformat-version: 1\nfor: deck-regiondoc\n---\n## anatomy\nthe lunate is carpal\n<!-- blank: span hidden=\"lunate\" b:a1b2c3 -->\n<!-- topic: deck-regiondoc -->\n<!-- id: card-personalbase -->\n",
    );
    let mut store = deck_store(&deck);
    store.get_or_insert("card-personalbase");
    store.save().unwrap();

    let out = alix_for(
        dir.path(),
        &["reset", "--orphans", dir.path().to_str().unwrap(), "--yes"],
    );

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("No orphaned progress to reset."),
        "a personal template reserves its base identity too: {}",
        stdout(&out)
    );
    let after = std::fs::read_to_string(store.path()).unwrap();
    assert!(
        after.contains("card-personalbase"),
        "the personal base card's history was pruned: {after}"
    );
}

#[test]
fn reset_orphans_clears_an_orphaned_document_whatever_the_live_deck_count() {
    // `doctor` scans the target root's whole aggregate, so `reset --orphans`
    // must too: reading only the named deck's own document hides the orphan
    // whenever the target holds exactly one live deck.
    for live_decks in [1usize, 2] {
        let dir = TempDir::new().unwrap();
        let store_path = dir.path().to_path_buf();
        let mut live: Vec<(PathBuf, String)> = Vec::new();
        for index in 0..live_decks {
            let deck = write(
                dir.path(),
                &format!("live{index}.md"),
                &format!(
                    "---\nformat-version: 1\nid: \"deck-live{index}\"\n---\n\
                     ## question {index}\nanswer\n<!-- id: card-live{index} -->\n"
                ),
            );
            let mut store = deck_store(&deck);
            let card = format!("card-live{index}");
            store.get_or_insert(&card);
            store.save().unwrap();
            live.push((store.path().to_path_buf(), card));
        }
        let ghost_path = alix::state::UserFiles::new(&store_path).progress_for("deck-ghost");
        let mut ghost =
            alix::store::Store::open_deck(&ghost_path, "deck-ghost", "ghost.md").unwrap();
        ghost.get_or_insert("card-ghost1");
        ghost.save().unwrap();

        let reset = &["reset", "--orphans", dir.path().to_str().unwrap(), "--yes"];
        let out = alix_for(dir.path(), reset);

        assert!(
            out.status.success(),
            "{live_decks} live deck(s): stderr: {}",
            stderr(&out)
        );
        assert!(
            stdout(&out).contains("Reset 1 orphaned key(s)."),
            "{live_decks} live deck(s): the deleted deck's key was not reported: {}",
            stdout(&out)
        );
        let ghost_text = std::fs::read_to_string(&ghost_path).unwrap();
        assert!(
            !ghost_text.contains("card-ghost1"),
            "{live_decks} live deck(s): the orphaned key survives in {}: {ghost_text}",
            ghost_path.display()
        );
        for (path, card) in &live {
            let text = std::fs::read_to_string(path).unwrap();
            assert!(
                text.contains(card.as_str()),
                "{live_decks} live deck(s): live progress for {card} was pruned: {text}"
            );
        }

        let out = alix_for(dir.path(), reset);
        assert!(
            stdout(&out).contains("No orphaned progress to reset."),
            "{live_decks} live deck(s): a swept target still reported orphans: {}",
            stdout(&out)
        );
    }
}

#[test]
fn reset_orphans_refuses_while_any_deck_like_file_in_the_target_cannot_be_read() {
    // A deck the parser rejects hides whatever ids it holds, so every key in
    // the target would look orphaned: the sweep stops instead of pruning.
    for (shape, broken, reason) in [
        (
            "an invalid card id",
            "---\nformat-version: 1\nid: \"deck-b\"\n---\n## q\na\n<!-- id: nope -->\n",
            "must hold a base `card-<token>` id",
        ),
        (
            "unclosed frontmatter",
            "---\nformat-version: 1\nid: \"deck-b\"\n## q\na\n<!-- id: card-b1 -->\n",
            "frontmatter never closes",
        ),
        (
            "a front without an answer",
            "## q\n<!-- id: card-b1 -->\n",
            "card front without an answer",
        ),
    ] {
        let dir = TempDir::new().unwrap();
        let store_path = dir.path().to_path_buf();
        let live = write(dir.path(), "live.md", VALID_DECK);
        let mut store = deck_store(&live);
        store.get_or_insert("card-math1");
        store.save().unwrap();
        let live_progress = store.path().to_path_buf();
        let ghost_path =
            write_progress_document(&store_path, "deck-ghost", "ghost.md", "\"card-ghost1\":{}");
        write(dir.path(), "broken.md", broken);
        let before = (
            std::fs::read_to_string(&live_progress).unwrap(),
            std::fs::read_to_string(&ghost_path).unwrap(),
        );

        let out = alix_for(
            dir.path(),
            &["reset", "--orphans", dir.path().to_str().unwrap(), "--yes"],
        );

        assert!(
            !out.status.success(),
            "{shape}: the sweep ran anyway: {}",
            stdout(&out)
        );
        assert!(
            stderr(&out).contains(reason),
            "{shape}: refused for another reason: {}",
            stderr(&out)
        );
        assert_eq!(
            before.0,
            std::fs::read_to_string(&live_progress).unwrap(),
            "{shape}: live progress changed"
        );
        assert_eq!(
            before.1,
            std::fs::read_to_string(&ghost_path).unwrap(),
            "{shape}: the orphaned document was pruned on an unreadable target"
        );
    }
}

#[test]
fn reset_orphans_spares_the_cards_of_a_deck_that_lost_its_frontmatter_id() {
    // Stripping the `id:` line drops the file out of the initialized listing;
    // its cards are still live cards, not orphans.
    let dir = TempDir::new().unwrap();
    let deck = write(dir.path(), "math.md", VALID_DECK);
    let mut store = deck_store(&deck);
    store.get_or_insert("card-math1");
    store.save().unwrap();
    let progress = store.path().to_path_buf();
    write(
        dir.path(),
        "math.md",
        "## What is 2 + 2?\n4\n<!-- id: card-math1 -->\n",
    );

    let out = alix_for(
        dir.path(),
        &["reset", "--orphans", dir.path().to_str().unwrap(), "--yes"],
    );

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("No orphaned progress to reset."),
        "the unstamped deck's live card was judged an orphan: {}",
        stdout(&out)
    );
    let after = std::fs::read_to_string(&progress).unwrap();
    assert!(after.contains("card-math1"), "live card pruned: {after}");
}

#[test]
fn reset_orphans_on_a_deck_file_spares_a_neighbours_live_progress() {
    // A deck file names one deck, so only that deck's document is judged: a
    // neighbour sharing the store root is not in the scan, and its live
    // progress is not an orphan.
    let dir = TempDir::new().unwrap();
    let target = write(dir.path(), "math.md", VALID_DECK);
    let neighbour = write(
        dir.path(),
        "other.md",
        "---\nformat-version: 1\nid: \"deck-otherdeck\"\n---\n## other\nb\n<!-- id: card-other1 -->\n",
    );

    let mut store = deck_store(&target);
    store.get_or_insert("card-math1");
    store.get_or_insert("orphan1");
    store.save().unwrap();
    let mut neighbour_store = deck_store(&neighbour);
    neighbour_store.get_or_insert("card-other1");
    neighbour_store.save().unwrap();

    let out = alix_for(dir.path(), &["reset", "--orphans", &target, "--yes"]);

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("Reset 1 orphaned key(s)."),
        "the deck file's own orphan was not cleared: {}",
        stdout(&out)
    );
    let after = std::fs::read_to_string(store.path()).unwrap();
    assert!(!after.contains("orphan1"), "orphan not cleared: {after}");
    assert!(
        after.contains("card-math1"),
        "the target's live card was pruned: {after}"
    );
    let neighbour_after = std::fs::read_to_string(neighbour_store.path()).unwrap();
    assert!(
        neighbour_after.contains("card-other1"),
        "a neighbouring deck's live progress was pruned: {neighbour_after}"
    );
}

#[test]
fn reset_orphans_names_a_target_that_is_neither_a_deck_file_nor_a_folder() {
    let dir = TempDir::new().unwrap();
    let dangling = dir.path().join("dangling.md");
    std::os::unix::fs::symlink(dir.path().join("gone.md"), &dangling).unwrap();

    for (shape, target) in [
        ("a path that does not exist", dir.path().join("missing.md")),
        ("a symlink to a deleted deck", dangling),
    ] {
        let out = alix_for(
            dir.path(),
            &["reset", "--orphans", target.to_str().unwrap(), "--yes"],
        );

        assert!(
            !out.status.success(),
            "{shape}: the sweep ran anyway: {}",
            stdout(&out)
        );
        assert!(
            stderr(&out).contains("is neither a deck file nor a folder"),
            "{shape}: refused for the wrong reason: {}",
            stderr(&out)
        );
    }
}

#[test]
fn deck_reset_drops_that_decks_personal_schedules() {
    let dir = TempDir::new().unwrap();
    let deck = write(dir.path(), "math.md", VALID_DECK);
    let other = write(
        dir.path(),
        "other.md",
        "---\nformat-version: 1\nid: deck-otherdeck\n---\n## Other\nanswer\n<!-- id: card-other1 -->\n",
    );

    let mut store = deck_store(&deck);
    let math_id = sample_personal_card(&deck, "deck-mathdeck");
    store.get_or_insert(&math_id);
    store.save().unwrap();
    let mut other_store = deck_store(&other);
    let other_id = sample_personal_card(&other, "deck-otherdeck");
    other_store.get_or_insert(&other_id);
    other_store.save().unwrap();

    let out = alix_for(dir.path(), &["reset", &deck, "--yes"]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));

    let reloaded = deck_store(&deck);
    assert!(
        reloaded.get(&math_id).is_none(),
        "the reset deck's own personal schedule should be dropped"
    );
    assert!(
        deck_store(&other).get(&other_id).is_some(),
        "another deck's personal schedule should survive"
    );
}

#[test]
fn deck_reset_without_yes_leaves_store_unchanged() {
    // A declined/failed confirmation must not partially apply the reset: the
    // deck's mastered flag, its personal card's schedule, and its authored
    // progress must all still be there afterwards, byte-for-byte.
    let dir = TempDir::new().unwrap();
    let deck = write(dir.path(), "math.md", VALID_DECK);

    let card_id = alix::deck::Deck::load(&deck).unwrap().cards[0]
        .id()
        .unwrap();
    let mut store = deck_store(&deck);
    store.get_or_insert(&card_id);
    store.set_deck_passed("deck-mathdeck", 0, &alix::store::ExamStamp::default());
    let personal_id = sample_personal_card(&deck, "deck-mathdeck");
    store.get_or_insert(&personal_id);
    store.save().unwrap();
    let before = std::fs::read_to_string(store.path()).unwrap();

    // No `--yes` and no TTY in the test subprocess: the command must error.
    let out = alix_for(dir.path(), &["reset", &deck]);
    assert!(
        !out.status.success(),
        "a no-TTY reset without --yes should error"
    );

    let after = std::fs::read_to_string(store.path()).unwrap();
    assert_eq!(
        before, after,
        "the store on disk must be untouched by a declined/failed reset"
    );
    let reloaded = deck_store(&deck);
    assert!(reloaded.deck_passed("deck-mathdeck"), "mastered flag wiped");
    assert!(reloaded.get(&card_id).is_some(), "authored progress wiped");
    assert!(
        reloaded.get(&personal_id).is_some(),
        "personal schedule wiped"
    );
}

#[test]
fn deck_reset_clears_a_mastery_only_store() {
    let dir = TempDir::new().unwrap();
    let deck = write(dir.path(), "math.md", VALID_DECK);
    let mut store = deck_store(&deck);
    store.set_deck_passed(
        "deck-mathdeck",
        alix::time::now_ms(),
        &alix::store::ExamStamp::default(),
    );
    store.save().unwrap();

    let out = alix_for(dir.path(), &["reset", &deck, "--yes"]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("Reset 0 card(s)."),
        "stdout: {}",
        stdout(&out)
    );
    assert!(
        !deck_store(&deck).deck_passed("deck-mathdeck"),
        "the mastery marker survived the reset"
    );
}

#[test]
fn targeted_reset_without_confirmation_names_the_card_and_preserves_it() {
    let dir = TempDir::new().unwrap();
    let deck = write(dir.path(), "math.md", VALID_DECK);
    let mut store = deck_store(&deck);
    store.get_or_insert("card-math1");
    store.save().unwrap();

    let out = alix_for(dir.path(), &["reset", &deck, "--card", "2 + 2"]);
    assert!(!out.status.success(), "stdout: {}", stdout(&out));
    assert!(
        stderr(&out).contains("Reset progress for What is 2 + 2?"),
        "stderr: {}",
        stderr(&out)
    );
    assert!(
        deck_store(&deck).get("card-math1").is_some(),
        "the unconfirmed targeted reset removed the card"
    );
}

#[test]
fn a_confirmed_personal_only_deck_reset_clears_the_schedule() {
    // A deck with ONLY a personal card (no authored progress, not mastered)
    // must still have that schedule cleared and persisted on a confirmed reset.
    let dir = TempDir::new().unwrap();
    let deck = write(dir.path(), "math.md", VALID_DECK);

    let mut store = deck_store(&deck);
    let personal_id = sample_personal_card(&deck, "deck-mathdeck");
    store.get_or_insert(&personal_id);
    store.save().unwrap();

    let out = alix_for(dir.path(), &["reset", &deck, "--yes"]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));

    let reloaded = deck_store(&deck);
    assert!(reloaded.get(&personal_id).is_none());
}

#[test]
fn an_unsupported_progress_document_version_is_rejected() {
    let dir = TempDir::new().unwrap();
    let deck = write(dir.path(), "math.md", VALID_DECK);
    let state_root = dir.path().to_path_buf();
    let store = write_progress_document(&state_root, "deck-mathdeck", "math.md", "");
    let text =
        std::fs::read_to_string(&store)
            .unwrap()
            .replacen("\"version\":1", "\"version\":999", 1);
    std::fs::write(&store, text).unwrap();

    let out = alix(&["stats", &deck]);
    assert!(!out.status.success());
}

#[test]
fn a_corrupt_progress_document_fails_without_overwriting_it() {
    // A damaged document must not be silently replaced with an empty one; the
    // command fails and the bytes on disk are preserved for recovery.
    let dir = TempDir::new().unwrap();
    let deck = write(dir.path(), "math.md", VALID_DECK);
    let garbage = "{ this is not valid json";
    let state_root = dir.path().to_path_buf();
    let store = alix::state::UserFiles::new(&state_root).progress_for("deck-mathdeck");
    std::fs::create_dir_all(store.parent().unwrap()).unwrap();
    std::fs::write(&store, garbage).unwrap();

    let out = alix(&["stats", &deck]);
    assert!(
        !out.status.success(),
        "a corrupt store should fail the command"
    );
    assert_eq!(garbage, std::fs::read_to_string(&store).unwrap());
}

/// Writes an executable fake `claude` at `dir/fake-claude` that drains stdin
/// (so the prompt write never races into a broken pipe) then prints `reply`
/// verbatim, and returns its path. Mirrors `testutil::fake_reply`, but the CLI
/// suite drives the built binary as a subprocess so it can't reach that crate
/// helper — the selected profile's `[ask] command` points at this script.
fn fake_claude(dir: &Path, reply: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let reply_path = dir.join("fake-reply.txt");
    std::fs::write(&reply_path, reply).unwrap();
    let script = dir.join("fake-claude");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\ncat >/dev/null; cat {}\n",
            reply_path.to_str().unwrap()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script.to_str().unwrap().to_string()
}

fn fake_reviewing_claude(dir: &Path) -> (String, PathBuf) {
    use std::os::unix::fs::PermissionsExt;

    let draft = dir.join("draft-reply.txt");
    let reviewed = dir.join("reviewed-reply.txt");
    let marker = dir.join("review-marker");
    let calls = dir.join("review-calls.txt");
    std::fs::write(&draft, "## Draft question\nDraft answer\n").unwrap();
    std::fs::write(&reviewed, "## Reviewed question\nReviewed answer\n").unwrap();
    let script = dir.join("fake-reviewing-claude");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\ncat >/dev/null\nprintf 'x\\n' >> \"{calls}\"\n\
             if test -e \"{marker}\"; then cat \"{reviewed}\"; \
             else : > \"{marker}\"; cat \"{draft}\"; fi\n",
            calls = calls.display(),
            marker = marker.display(),
            reviewed = reviewed.display(),
            draft = draft.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    (script.display().to_string(), calls)
}

fn fake_two_reply_claude(dir: &Path, draft_text: &str, reviewed_text: &str) -> String {
    use std::os::unix::fs::PermissionsExt;

    let draft = dir.join("source-draft-reply.txt");
    let reviewed = dir.join("source-reviewed-reply.txt");
    let marker = dir.join("source-review-marker");
    std::fs::write(&draft, draft_text).unwrap();
    std::fs::write(&reviewed, reviewed_text).unwrap();
    let script = dir.join("fake-source-reviewing-claude");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\ncat >/dev/null\n\
             if test -e \"{marker}\"; then cat \"{reviewed}\"; \
             else : > \"{marker}\"; cat \"{draft}\"; fi\n",
            marker = marker.display(),
            reviewed = reviewed.display(),
            draft = draft.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script.display().to_string()
}

#[test]
fn augment_target_format_caches_a_reshape() {
    // `deck augment --target format` reshapes a badly-shaped plain card and
    // writes the result to the deck's augmentation document, never rewriting
    // the card text. The deck is already initialized; augment open only
    // maintains missing card ids. The Claude call is faked by a config-wired
    // CLI.
    let dir = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "parts.md",
        "---\nformat-version: 1\nid: \"deck-parts\"\n---\n## List the parts\nA, B, C\n<!-- id: card-parts1 -->\n",
    );
    // The model returns a structured reshape for card index 0: a list body and a
    // line-by-line mode suggestion.
    let cli = fake_claude(
        dir.path(),
        r#"{"0": {"back": ["A", "B", "C"], "mode": "line"}}"#,
    );
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        dir.path(),
        &settings,
        &["deck", "augment", &deck, "--target", "format"],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));

    // The reshape is cached in the state root, not written back into the deck.
    let cached = augmentation_text(&deck);
    assert!(cached.contains("\"A\""), "augmentation: {cached}");
    assert!(cached.contains("LineByLine"), "augmentation: {cached}");
    // The card's own text and token are untouched (format is display-only). The
    // deck identity remains the initialized identity.
    let deck_after = std::fs::read_to_string(&deck).unwrap();
    assert!(
        deck_after.contains("## List the parts\nA, B, C\n<!-- id: card-parts1 -->\n"),
        "card text and token preserved: {deck_after}"
    );
    assert!(
        deck_after.starts_with("---\nformat-version: 1\nid: \"deck-"),
        "the deck keeps its initialized frontmatter id: {deck_after}"
    );
}

#[test]
fn augment_target_format_also_covers_a_decks_personal_card() {
    let dir = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "parts.md",
        "---\nformat-version: 1\nid: \"deck-parts\"\n---\n## List the parts\nA, B, C\n<!-- id: card-parts1 -->\n",
    );

    let mut store = deck_store(&deck);
    let personal_id = sample_personal_card(&deck, "deck-parts");
    store.get_or_insert(&personal_id);
    store.save().unwrap();

    // The deck's one plain card is warmed at index 0; the deck's one personal
    // card follows it at index 1.
    let cli = fake_claude(dir.path(), r#"{"1": {"back": ["X", "Y"], "mode": "line"}}"#);
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        dir.path(),
        &settings,
        &["deck", "augment", &deck, "--target", "format"],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));

    let cached = augmentation_text(&deck);
    assert!(
        cached.contains(personal_id.as_str()),
        "augmentation should key a format entry by the personal card's id: {cached}"
    );
    assert!(cached.contains("\"X\""), "augmentation: {cached}");
}

#[test]
fn augment_target_format_skips_a_personal_card_colliding_with_a_real_deck_card() {
    // A hand-edited personal file can address a card by an id a deck card
    // already owns. `deck augment --target format` filters those out, or one
    // card is warmed twice and the format cache entry keyed by that id
    // reshapes the authored card from personal content.
    let dir = TempDir::new().unwrap();
    let deck_text = "---\nformat-version: 1\nid: \"deck-parts\"\n---\n## List the parts\nA, B, C\n<!-- id: card-parts1 -->\n";
    let deck = write(dir.path(), "parts.md", deck_text);

    let store = deck_store(&deck);
    // The personal card carries the deck card's own id.
    alix::personal::append_cards(
        Path::new(&deck),
        "deck-parts",
        "## List the parts\nA, B, C\n<!-- id: card-parts1 -->\n",
    )
    .unwrap();
    store.save().unwrap();

    // Only one item should ever be warmed (the real deck card): asserting
    // "1 of 1" below is what pins the count down.
    let cli = fake_claude(
        dir.path(),
        r#"{"0": {"back": ["A", "B", "C"], "mode": "line"}}"#,
    );
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        dir.path(),
        &settings,
        &["deck", "augment", &deck, "--target", "format"],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("augmented 1 of 1 cards"),
        "the colliding orphan must not be double-counted alongside the real card: {}",
        stdout(&out)
    );
}

#[test]
fn missing_backend_reports_install_hint() {
    // Pointing `[ask] command` at a nonexistent binary yields the install hint,
    // not a raw OS error. Uses `deck generate` (no TTY needed) to reach the runner.
    let dir = TempDir::new().unwrap();
    let out = alix_for_with_settings(
        dir.path(),
        "[ask]\ncommand = \"/nonexistent/claude-xyz\"\ntimeout_secs = 5\n",
        &["deck", "generate", "https://example.org/page", "--print"],
    );
    let err = stderr(&out);
    assert!(!out.status.success(), "a missing backend must fail: {err}");
    assert!(
        err.contains("is it installed"),
        "should hint at installation: {err}"
    );
}

/// Creates `n` small files in `dir`, each `bytes` bytes, to simulate a large
/// source tree.
fn make_large_tree(dir: &std::path::Path, n: usize, bytes: usize) {
    let content = vec![0u8; bytes];
    for i in 0..n {
        std::fs::write(dir.join(format!("f{i}.bin")), &content).unwrap();
    }
}

#[test]
fn oversized_local_source_without_yes_bails_with_guidance() {
    // An oversized source tree with no TTY and no --yes must bail.
    let dir = TempDir::new().unwrap();
    // Write enough bytes to exceed the 5 MB default threshold.
    make_large_tree(dir.path(), 10, 600_000); // 6 MB total
    let src = dir.path().to_str().unwrap();
    let out = alix_for_with_settings(
        dir.path(),
        // A nonexistent backend: we never reach the model, but we need the guard to fire.
        "[ask]\ncommand = \"/nonexistent/claude-xyz\"\ntimeout_secs = 5\n",
        &["deck", "generate", src, "--print"],
    );
    let err = stderr(&out);
    assert!(!out.status.success(), "should fail without --yes: {err}");
    // The error must name the guard condition and point at the fix.
    assert!(err.contains("--yes"), "error must mention --yes: {err}");
    assert!(
        err.contains("large source tree") || err.contains("files"),
        "error must describe the source size: {err}"
    );
}

#[test]
fn oversized_local_source_with_yes_proceeds_past_the_guard() {
    // With --yes the guard is bypassed and we reach the backend (which may fail
    // because the binary doesn't exist — that's fine; what matters is we got
    // past the size check).
    let dir = TempDir::new().unwrap();
    make_large_tree(dir.path(), 10, 600_000); // 6 MB total
    let src = dir.path().to_str().unwrap();
    let out = alix_for_with_settings(
        dir.path(),
        "[ask]\ncommand = \"/nonexistent/claude-xyz\"\ntimeout_secs = 5\n",
        &["deck", "generate", src, "--yes", "--print"],
    );
    let err = stderr(&out);
    // The error must NOT be the guard refusal — it should be the missing-binary
    // hint (or something from the model runner).
    assert!(
        !err.contains("pass --yes to proceed"),
        "guard must not fire with --yes: {err}"
    );
    // It should have reached the backend and failed there instead.
    assert!(
        err.contains("is it installed") || err.contains("nonexistent"),
        "should reach the backend: {err}"
    );
}

#[test]
fn undersized_local_source_proceeds_without_yes() {
    // A source tree under the threshold passes the guard silently without --yes.
    let dir = TempDir::new().unwrap();
    write(dir.path(), "small.txt", "hello world\n");
    let out = alix_for_with_settings(
        dir.path(),
        "[ask]\ncommand = \"/nonexistent/claude-xyz\"\ntimeout_secs = 5\n",
        &[
            "workspace",
            "generate",
            dir.path().to_str().unwrap(),
            "--yes",
        ],
    );
    let err = stderr(&out);
    // Must not hit the guard — passes through to the backend.
    assert!(
        !err.contains("pass --yes to proceed"),
        "guard must not fire for small trees: {err}"
    );
    // Guard against vacuous passes (this test once kept invoking a deleted
    // `deck generate` spelling): the run must get as far as the explore pass.
    assert!(
        err.contains("Exploring") || err.contains("is it installed"),
        "should reach the exploration/backend: {err}"
    );
}

#[test]
fn a_leftover_staging_dir_blocks_a_headless_rebuild_until_confirmed() {
    let dir = TempDir::new().unwrap();
    let src = dir.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    write(&src, "notes.md", "# some source material\n");
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let staging = dir.path().join(".ws.building");
    std::fs::create_dir_all(&staging).unwrap();
    write(&staging, "orphan.md", "## q\na\n");
    // Without --yes: headless (no TTY) — confirm bails before any exploration.
    let settings = "[ask]\ncommand = \"/nonexistent/claude-xyz\"\ntimeout_secs = 5\n";
    let out = alix_for_with_settings(
        dir.path(),
        settings,
        &[
            "workspace",
            "generate",
            src.to_str().unwrap(),
            "--into",
            ws.to_str().unwrap(),
        ],
    );
    assert!(!out.status.success(), "should fail without confirmation");
    let err = stderr(&out);
    assert!(
        err.contains(staging.to_str().unwrap())
            || err.contains("holds files from a previous build"),
        "should mention the staging path or the confirm question: {err}"
    );
    assert!(
        !err.contains("Exploring"),
        "should bail before spending on exploration: {err}"
    );
    assert!(
        staging.is_dir(),
        "declining must leave the staging dir alone"
    );

    // With --yes: the staging confirm is skipped, so the run reaches the
    // (fake) backend failure.
    let out = alix_for_with_settings(
        dir.path(),
        settings,
        &[
            "workspace",
            "generate",
            src.to_str().unwrap(),
            "--into",
            ws.to_str().unwrap(),
            "--yes",
        ],
    );
    let err = stderr(&out);
    assert!(
        err.contains("is it installed") || err.contains("nonexistent"),
        "should get past the staging confirm to the exploration/backend failure: {err}"
    );
}

#[test]
fn doctor_on_a_valid_deck_reports_its_cards() {
    let dir = TempDir::new().unwrap();
    let deck = write(dir.path(), "math.md", VALID_DECK);
    let out = alix(&["doctor", &deck]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(stdout(&out).contains("1 cards"), "stdout: {}", stdout(&out));
}

#[test]
fn alix_check_is_not_a_command() {
    let dir = TempDir::new().unwrap();
    let deck = write(dir.path(), "math.md", VALID_DECK);
    let out = alix(&["check", &deck]);
    assert!(
        !out.status.success(),
        "`alix check` must not be a command (clap should error)"
    );
}

#[test]
fn doctor_backends_reports_a_missing_backend() {
    // Pointing `[ask] command` at a nonexistent binary → the health probe
    // reports a not-installed message and the command exits with failure.
    let dir = TempDir::new().unwrap();
    let out = alix_for_with_settings(
        dir.path(),
        "[ask]\ncommand = \"/nonexistent/no-such-cli\"\ntimeout_secs = 5\n",
        &["doctor", "--backends"],
    );
    assert!(
        !out.status.success(),
        "a missing backend must exit with failure"
    );
    let combined = format!("{}{}", stdout(&out), stderr(&out));
    assert!(
        combined.contains("installed") || combined.contains("not found") || combined.contains('✗'),
        "output should report the failure: {combined}"
    );
}

#[test]
fn doctor_backends_reports_a_working_backend() {
    // A fake CLI that drains stdin and prints a reply → the probe reports ✓.
    let dir = TempDir::new().unwrap();
    let cli = fake_claude(dir.path(), "OK");
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(dir.path(), &settings, &["doctor", "--backends"]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let combined = format!("{}{}", stdout(&out), stderr(&out));
    assert!(
        combined.contains('✓') || combined.contains("ready") || combined.contains("ok"),
        "output should report success: {combined}"
    );
}

#[test]
fn doctor_all_backends_probes_each() {
    // `--all` probes all four backends and prints a line per backend.  All
    // will fail (none are installed in CI), but there must be output for each.
    let dir = TempDir::new().unwrap();
    let out = alix_for_with_settings(
        dir.path(),
        "[ask]\ntimeout_secs = 5\n",
        &["doctor", "--all-backends"],
    );
    // --all always exits with the overall status but must produce output for
    // each of the four backends.
    let combined = format!("{}{}", stdout(&out), stderr(&out));
    for name in ["claude", "gemini", "codex", "copilot"] {
        assert!(
            combined.contains(name),
            "output must mention '{name}': {combined}"
        );
    }
}

/// A store JSON fragment for one card: a Recall schedule in FSRS state 2
/// (`review`) due in the past, a Reconstruct schedule in state 1 (`learning`)
/// also past-due, and a Recognize schedule in state 2 due in the past.
fn both_depths_due_card(card_id: &str) -> String {
    format!(
        r#""{card_id}":{{"introduced_ms":1000,"recall":{{"stability":10.0,"difficulty":5.0,"reps":5,"lapses":0,"state":2,"scheduled_days":20,"last_review_ms":1000,"due_ms":2000,"learning_goods":2}},"reconstruct":{{"stability":8.0,"difficulty":5.0,"reps":3,"lapses":0,"state":1,"scheduled_days":10,"last_review_ms":1000,"due_ms":2000,"learning_goods":1}},"recognize":{{"stability":9.0,"difficulty":5.0,"reps":2,"lapses":0,"state":2,"scheduled_days":15,"last_review_ms":1000,"due_ms":2000,"learning_goods":2}},"total_reviews":5,"total_passes":5}}"#
    )
}

#[test]
fn list_shows_a_blank_cards_masked_question_on_one_line() {
    let dir = TempDir::new().unwrap();
    let deck_text = "---\nformat-version: 1\nid: deck-cardsdeck\n---\n## anatomy\nthe lunate sits beside the hamate\n<!-- blank: span hidden=\"lunate\" b:a1b2c3 -->\n<!-- blank: span hidden=\"hamate\" b:d4e5f6 -->\n<!-- id: card-q1 -->\n";
    let deck = write(dir.path(), "cards.md", deck_text);
    let out = alix_for(dir.path(), &["list", &deck]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let result = stdout(&out);
    assert!(
        result.contains("anatomy the ____ sits beside the …")
            && result.contains("anatomy the … sits beside the ____"),
        "each card lists its question on one line with its gap and its sibling folded: {result}"
    );
    assert!(
        !result.contains("lunate") && !result.contains("hamate"),
        "a listing never shows a blank's answer: {result}"
    );
    assert!(
        !result.contains('⍰') && !result.contains('⬚'),
        "a listing never shows a raw marker: {result}"
    );
}

#[test]
fn list_shows_three_per_depth_cells_shallow_to_deep() {
    let dir = TempDir::new().unwrap();
    // Card 1: schedules at every depth, all past due.
    // Card 2: recall=learning only — no reconstruct or recognize schedule.
    let deck_text = "---\nformat-version: 1\nid: deck-cardsdeck\n---\n## Q1\nA1\n<!-- id: card-q1 -->\n\n## Q2\nA2\n<!-- id: card-q2 -->\n";
    let deck = write(dir.path(), "cards.md", deck_text);
    let cards = alix::parser::parse_str("cards.md", deck_text).unwrap();
    let (id1, id2) = (cards[0].id().unwrap(), cards[1].id().unwrap());
    let card1 = both_depths_due_card(&id1);
    let card2 = format!(
        r#""{id2}":{{"introduced_ms":1000,"recall":{{"stability":1.0,"difficulty":5.0,"reps":1,"lapses":0,"state":1,"scheduled_days":0,"last_review_ms":1000,"due_ms":2000,"learning_goods":1}},"total_reviews":1,"total_passes":1}}"#
    );
    let state_root = dir.path().to_path_buf();
    write_progress_document(
        &state_root,
        "deck-cardsdeck",
        "cards.md",
        &format!("{card1},{card2}"),
    );
    let out = alix_for(dir.path(), &["list", &deck]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let result = stdout(&out);
    // Cell order is recognize|recall|reconstruct, shallow to deep, each cell
    // its state plus due, right-aligned to a fixed 11 so rows line up.
    assert!(
        result.contains("[ review due| review due|  learn due]"),
        "three cells shallow to deep, each state plus due: {result}"
    );
    // An absent schedule shows a bare `-` in its own cell.
    assert!(
        result.contains("[          -|  learn due|          -]"),
        "a depth without a schedule shows '-': {result}"
    );
}

#[test]
fn stats_shows_per_depth_due_counts() {
    let dir = TempDir::new().unwrap();
    let deck_text =
        "---\nformat-version: 1\nid: deck-statsdeck\n---\n## Q1\nA1\n<!-- id: card-q1 -->\n";
    let deck = write(dir.path(), "stats.md", deck_text);
    let card_id = alix::parser::parse_str("stats.md", deck_text).unwrap()[0]
        .id()
        .unwrap();
    let card = both_depths_due_card(&card_id);
    let state_root = dir.path().to_path_buf();
    write_progress_document(&state_root, "deck-statsdeck", "stats.md", &card);
    let out = alix_for(dir.path(), &["stats", &deck]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let result = stdout(&out);
    assert!(
        result.contains("due now (recall):      1"),
        "the past-due recall schedule must be counted: {result}"
    );
    assert!(
        result.contains("due now (reconstruct): 1"),
        "the past-due reconstruct schedule must be counted: {result}"
    );
    assert!(
        result.contains("due now (recognize):   1"),
        "the past-due recognize schedule must be counted: {result}"
    );
}

// ── common.rs: target/workspace resolution errors ───────────────────────────

#[test]
fn a_nonexistent_target_errors_neither_deck_nor_folder() {
    let dir = TempDir::new().unwrap();
    let ghost = dir.path().join("ghost");
    let out = alix_for(dir.path(), &["stats", ghost.to_str().unwrap()]);
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("neither a deck file nor a folder"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn an_empty_folder_target_errors_no_decks() {
    let dir = TempDir::new().unwrap();
    let empty = dir.path().join("empty");
    std::fs::create_dir(&empty).unwrap();
    let out = alix_for(dir.path(), &["stats", empty.to_str().unwrap()]);
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("no decks in"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn importing_into_a_nonexistent_workspace_errors() {
    let dir = TempDir::new().unwrap();
    let tsv = write(dir.path(), "cards.tsv", "Q1\tA1\n");
    let ghost_ws = dir.path().join("ghost-ws");
    let out = alix_for(
        dir.path(),
        &[
            "deck",
            "import",
            &tsv,
            "--workspace",
            ghost_ws.to_str().unwrap(),
        ],
    );
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("no folder at"),
        "stderr: {}",
        stderr(&out)
    );
}

// ── `alix config` ────────────────────────────────────────────────────────────

#[test]
fn config_bare_shows_key_bindings_and_ask_settings() {
    let dir = TempDir::new().unwrap();
    let out = alix_for(dir.path(), &["config"]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("key bindings:"), "{text}");
    assert!(text.contains("ask:"), "{text}");
    assert!(text.contains("generate:"), "{text}");
}

#[test]
fn config_init_writes_a_file_then_refuses_to_clobber_it() {
    let home = TempDir::new().unwrap();
    let out = alix_env(&["config", "--init"], home.path(), &[]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(stdout(&out).contains("wrote "), "{}", stdout(&out));

    let out2 = alix_env(&["config", "--init"], home.path(), &[]);
    assert!(
        !out2.status.success(),
        "a second --init must refuse to clobber"
    );
    assert!(
        stderr(&out2).contains("already exists"),
        "stderr: {}",
        stderr(&out2)
    );
}

#[test]
fn bug_report_collects_the_log_of_the_instance_the_user_actually_ran() {
    let home = TempDir::new().unwrap();
    let decks = home.path().join("decks");
    let reports = home.path().join("reports");
    std::fs::create_dir_all(&decks).unwrap();
    add_profile(home.path(), "main", &decks);
    let state = test_state_dir(home.path());
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(
        state.join("alix-test-9f86d081.log"),
        "target=select card=card-sentinel00000000000000 tier=seen due=1\n",
    )
    .unwrap();

    let output = alix_env(
        &["bug-report", "--out", reports.to_str().unwrap()],
        home.path(),
        &[],
    );
    assert!(output.status.success(), "{}", stderr(&output));

    let archive = std::fs::read_dir(&reports)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .next()
        .expect("one archive");
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&archive).unwrap()).unwrap();
    let mut text = String::new();
    for index in 0..zip.len() {
        use std::io::Read;
        zip.by_index(index)
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
    }
    assert!(
        text.contains("card-sentinel00000000000000"),
        "the running instance's log must be in the bundle: {text}"
    );
}

#[test]
fn bug_report_archive_names_the_version_it_came_from() {
    let home = TempDir::new().unwrap();
    let decks = home.path().join("decks");
    let reports = home.path().join("reports");
    std::fs::create_dir_all(&decks).unwrap();
    add_profile(home.path(), "main", &decks);

    let output = alix_env(
        &["bug-report", "--out", reports.to_str().unwrap()],
        home.path(),
        &[],
    );
    assert!(output.status.success(), "{}", stderr(&output));

    let name = std::fs::read_dir(&reports)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .next()
        .expect("one archive");
    assert!(
        name.contains(env!("CARGO_PKG_VERSION")),
        "the frozen shape is alix-bug-report-<version>-<UTC>.zip, got `{name}`"
    );
}

#[test]
fn bug_report_include_deck_adds_exactly_the_requested_deck_verbatim() {
    let home = TempDir::new().unwrap();
    let decks = home.path().join("decks");
    let reports = home.path().join("reports");
    let outside = TempDir::new().unwrap();
    std::fs::create_dir_all(&decks).unwrap();
    add_profile(home.path(), "main", &decks);
    let requested = outside.path().join("requested-private-name.md");
    let requested_bytes = b"---\nformat-version: 1\nid: deck-requested123\n---\n## requested-front\nrequested-back\n> [!NOTE]\n> requested-authored-note\n<!-- id: card-requested123 -->\n";
    std::fs::write(&requested, requested_bytes).unwrap();
    std::fs::write(
        decks.join("other.md"),
        "---\nformat-version: 1\nid: deck-other123456\n---\n## other-front\nother-back\n<!-- id: card-other123456 -->\n",
    )
    .unwrap();
    std::fs::write(
        outside.path().join("requested-private-name.local.md"),
        "personal-sidecar-sentinel",
    )
    .unwrap();

    let output = alix_env(
        &[
            "bug-report",
            "--out",
            reports.to_str().unwrap(),
            "--include-deck",
            requested.to_str().unwrap(),
        ],
        home.path(),
        &[],
    );
    assert!(output.status.success(), "{}", stderr(&output));

    let archive = std::fs::read_dir(&reports)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .next()
        .expect("one archive");
    let mut zip = zip::ZipArchive::new(std::fs::File::open(archive).unwrap()).unwrap();
    let mut included = Vec::new();
    {
        use std::io::Read;
        zip.by_name("deck.md")
            .unwrap()
            .read_to_end(&mut included)
            .unwrap();
    }
    assert_eq!(requested_bytes, included.as_slice());
    let mut report = String::new();
    {
        use std::io::Read;
        zip.by_name("report.md")
            .unwrap()
            .read_to_string(&mut report)
            .unwrap();
    }
    assert!(report.contains("requested-private-name.md"), "{report}");
    let commit = alix::commit_label();
    assert!(
        report.contains(&format!("\nCommit: {commit}\n")),
        "the report names the build's commit: {report}"
    );

    let mut all = String::new();
    for index in 0..zip.len() {
        use std::io::Read;
        zip.by_index(index)
            .unwrap()
            .read_to_string(&mut all)
            .unwrap();
    }
    assert!(!all.contains("other-front"), "{all}");
    assert!(!all.contains("personal-sidecar-sentinel"), "{all}");
}

#[test]
fn bug_report_include_deck_can_never_attach_a_personal_sidecar() {
    let home = TempDir::new().unwrap();
    let decks = home.path().join("decks");
    let reports = home.path().join("reports");
    std::fs::create_dir_all(&decks).unwrap();
    add_profile(home.path(), "main", &decks);
    let sidecar = decks.join("private.local.md");
    std::fs::write(&sidecar, "personal-sidecar-sentinel").unwrap();

    let output = alix_env(
        &[
            "bug-report",
            "--out",
            reports.to_str().unwrap(),
            "--include-deck",
            sidecar.to_str().unwrap(),
        ],
        home.path(),
        &[],
    );

    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("personal sidecar"),
        "{}",
        stderr(&output)
    );
    assert!(!reports.exists());
}

#[test]
fn a_bug_report_holds_both_config_files() {
    let home = TempDir::new().unwrap();
    let decks = home.path().join("decks");
    let reports = home.path().join("reports");
    std::fs::create_dir_all(&decks).unwrap();
    std::fs::create_dir_all(test_config_dir(home.path())).unwrap();
    std::fs::write(
        decks.join("private-name.md"),
        "---\nformat-version: 1\nid: deck-private123\n---\n## private-front\nprivate-back\n<!-- id: card-private123 -->\n",
    )
    .unwrap();
    let config_path = test_config_dir(home.path()).join("config.toml");
    let main_token = "0123456789abcdef0123456789abcdef";
    let other_token = "fedcba9876543210fedcba9876543210";
    install_profile_fixture(
        home.path(),
        "main",
        &decks,
        &format!("[ai]\nmodel = \"{main_token}\"\n"),
    );
    add_profile(home.path(), "other", &home.path().join("other-decks"));
    write_token_file(home.path(), "main", main_token);
    write_token_file(home.path(), "other", other_token);
    std::fs::write(
        &config_path,
        format!("# shared settings\n[ai]\nmodel = \"{other_token}\"\n"),
    )
    .unwrap();

    let output = alix_env(
        &["bug-report", "--out", reports.to_str().unwrap()],
        home.path(),
        &[],
    );

    assert!(output.status.success(), "{}", stderr(&output));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("alix-bug-report-"), "{stdout}");
    assert!(stdout.contains("included"), "{stdout}");
    let archives = std::fs::read_dir(&reports)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    assert_eq!(1, archives.len(), "{archives:?}");
    let bytes = std::fs::read(&archives[0]).unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
    assert!(zip.by_name("config.toml").is_ok(), "shared config missing");
    assert!(
        zip.by_name("config.profile.toml").is_ok(),
        "profile config missing"
    );
    let mut entries = String::new();
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).unwrap();
        entries.push_str(&entry.name().unwrap());
        entries.push('\n');
        std::io::Read::read_to_string(&mut entry, &mut entries).unwrap();
    }
    assert!(entries.contains("[ai]"), "{entries}");
    for private in [
        main_token,
        other_token,
        "private-name",
        "private-front",
        "private-back",
    ] {
        assert!(
            !bytes
                .windows(private.len())
                .any(|window| window == private.as_bytes()),
            "archive leaked {private:?}"
        );
        assert!(
            !entries.contains(private),
            "an archive entry leaked {private:?}"
        );
    }

    let timestamp = archives[0]
        .file_stem()
        .and_then(|stem| stem.to_str())
        .and_then(|stem| stem.strip_prefix(&format!("alix-bug-report-{}-", alix::VERSION)))
        .unwrap();
    let now_ms = chrono::NaiveDateTime::parse_from_str(timestamp, "%Y%m%dT%H%M%SZ")
        .unwrap()
        .and_utc()
        .timestamp_millis() as u64;
    let direct_out = home.path().join("direct");
    let profile_path = test_config_dir(home.path()).join("profiles/main.toml");
    let direct = alix::bug_report::write_bundle_with(&alix::bug_report::BundleOptions {
        root: &decks,
        out_dir: &direct_out,
        config_files: &[config_path, profile_path],
        log_paths: &[],
        include_deck: None,
        home: home.path(),
        tokens: &[main_token.to_string(), other_token.to_string()],
        now_ms,
    })
    .unwrap();
    assert_eq!(bytes, std::fs::read(direct.path).unwrap());
}

#[test]
fn bug_report_calls_its_profile_boundary_a_decks_root() {
    let home = TempDir::new().unwrap();
    let decks_root = home.path().join("not-a-folder");
    add_profile(home.path(), "main", &decks_root);
    std::fs::remove_dir(&decks_root).unwrap();
    std::fs::write(&decks_root, "not a directory\n").unwrap();
    let reports = home.path().join("reports");

    let out = raw_alix_env(
        &["bug-report", "--out", reports.to_str().unwrap()],
        home.path(),
        &[],
    );

    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("is not a decks root"),
        "{}",
        stderr(&out)
    );
    assert!(!stderr(&out).contains("decks folder"), "{}", stderr(&out));
}

// ── `alix doctor` ────────────────────────────────────────────────────────────

#[test]
fn doctor_bare_reports_config_store_and_decks_sections() {
    let dir = TempDir::new().unwrap();
    let out = alix_for(dir.path(), &["doctor"]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let text = format!("{}{}", stdout(&out), stderr(&out));
    assert!(text.contains("config"), "{text}");
    assert!(text.contains("store"), "{text}");
    assert!(text.contains("decks"), "{text}");
    assert!(
        text.contains("log") && text.contains("alix-main-") && text.contains(".log"),
        "{text}"
    );
}

/// Every optional external tool alix shells out to reports the same way when
/// it is absent: named, warned (never failed), with a remedy naming the tool.
/// A new tool is a new row here, not a new test.
#[test]
fn every_optional_external_tool_warns_with_its_remedy_when_absent() {
    let home = tempfile::tempdir().unwrap();
    let decks = tempfile::tempdir().unwrap();
    add_profile(home.path(), "main", decks.path());
    // An empty PATH makes every external dependency deterministically absent
    // without touching this process's environment.
    let out = alix_env(&["doctor"], home.path(), &[("PATH", "")]);
    let text = format!("{}{}", stdout(&out), stderr(&out));

    // The remedy fragment must be text that appears ONLY in the remedy, never
    // in the tool's own name or purpose line, or the assertion passes on the
    // wrong evidence (caught by mutating a remedy and watching this stay green).
    for (label, remedy_fragment) in [
        ("share", "pipx install magic-wormhole"),
        ("diagrams", "cargo install sekien"),
    ] {
        assert!(
            text.contains(label),
            "doctor never names the `{label}` tool, got:\n{text}"
        );
        assert!(
            text.contains(remedy_fragment),
            "doctor's `{label}` row omits its remedy `{remedy_fragment}`, got:\n{text}"
        );
    }
    assert!(
        out.status.success(),
        "a missing optional tool must warn, never fail the run; stderr: {}",
        stderr(&out)
    );
}

#[test]
fn bare_and_rooted_doctor_share_the_in_folder_store() {
    let decks = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    std::fs::write(decks.path().join("q.md"), VALID_DECK).unwrap();
    add_profile(home.path(), "main", decks.path());
    let dir = decks.path().to_str().unwrap();
    let in_folder = decks.path().display().to_string();

    // No DIR: the selected profile branch uses the in-folder store.
    let bare =
        String::from_utf8_lossy(&alix_env(&["doctor"], home.path(), &[]).stdout).into_owned();
    assert!(bare.contains(&in_folder), "bare doctor store, got:\n{bare}");

    // Explicit root resolves to the SAME store (no divergence between the two).
    let rooted =
        String::from_utf8_lossy(&alix_env(&["doctor", dir], home.path(), &[]).stdout).into_owned();
    assert!(
        rooted.contains(&in_folder),
        "rooted doctor store, got:\n{rooted}"
    );
}

#[test]
fn doctor_on_a_folder_target_scopes_to_its_own_store() {
    let dir = TempDir::new().unwrap();
    write(dir.path(), "a.md", VALID_DECK);
    let out = alix_for(dir.path(), &["doctor", dir.path().to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(stdout(&out).contains("1 deck across"), "{}", stdout(&out));
}

#[test]
fn doctor_reports_a_broken_config_as_a_failing_finding() {
    let dir = TempDir::new().unwrap();
    let out = alix_for_with_settings(dir.path(), "[review]\nfrobnicate = 1\n", &["doctor"]);
    assert!(!out.status.success(), "a broken config should fail doctor");
    let text = format!("{}{}", stdout(&out), stderr(&out));
    assert!(text.contains("config"), "{text}");
}

#[test]
fn doctor_surfaces_a_malformed_image_embed() {
    let dir = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "marker.md",
        "## q\nanswer\n![]()\n![x](oops\n<!-- id: card-markerq01 -->\n",
    );
    let out = alix(&["doctor", &deck]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let err = stderr(&out);
    assert!(err.contains("malformed") && err.contains("image"), "{err}");
}

#[test]
fn doctor_warns_on_a_missing_image_referenced_by_the_embed() {
    let dir = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "pic.md",
        "## pic\nphoto\n![](gone.png)\n<!-- id: card-picq01 -->\n",
    );
    let out = alix(&["doctor", &deck]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(stderr(&out).contains("missing image"), "{}", stderr(&out));
}

// ── `stats`/`list`/`reset` agree with the served root's store ───────────────

#[test]
fn stats_on_an_unrelated_loose_deck_is_refused_by_the_profile_root() {
    let root = tempfile::tempdir().unwrap();
    let configured = root.path().join("configured");
    let unrelated = root.path().join("unrelated");
    std::fs::create_dir(&configured).unwrap();
    std::fs::create_dir(&unrelated).unwrap();
    let deck = write(&unrelated, "math.md", VALID_DECK);

    let garbage = "{ this is not valid json";
    let progress = alix::state::UserFiles::new(&unrelated).progress_for("deck-mathdeck");
    std::fs::create_dir_all(progress.parent().unwrap()).unwrap();
    std::fs::write(&progress, garbage).unwrap();

    let out = alix_for(&configured, &["stats", &deck]);
    assert!(
        !out.status.success(),
        "an unowned loose deck must be refused by the selected profile: \
         stdout:\n{}",
        stdout(&out)
    );
}

#[test]
fn reset_all_reads_the_profile_root_store() {
    // Same discriminator as above, against `reset --all`.
    let decks = tempfile::tempdir().unwrap();
    write(decks.path(), "math.md", VALID_DECK);

    let garbage = "{ this is not valid json";
    let progress = alix::state::UserFiles::new(decks.path()).progress_for("deck-mathdeck");
    std::fs::create_dir_all(progress.parent().unwrap()).unwrap();
    std::fs::write(&progress, garbage).unwrap();

    let out = alix_for(decks.path(), &["reset", "--all", "--yes"]);
    assert!(
        !out.status.success(),
        "reset --all must read the decks directory state root: stdout:\n{}",
        stdout(&out)
    );
}

// ── `alix share` / `alix receive` ────────────────────────────────────────────

#[test]
fn share_on_a_nonexistent_path_errors() {
    let dir = TempDir::new().unwrap();
    let ghost = dir.path().join("ghost.md");
    let out = alix_for(dir.path(), &["share", ghost.to_str().unwrap()]);
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("neither a deck file nor a folder"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn share_on_a_folder_with_no_decks_errors() {
    let dir = TempDir::new().unwrap();
    let empty = dir.path().join("empty");
    std::fs::create_dir(&empty).unwrap();
    add_profile(dir.path(), "main", dir.path());
    let out = alix_env(
        &["share", empty.to_str().unwrap()],
        dir.path(),
        &[("PATH", "/nonexistent-empty-bin")],
    );
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("nothing to share"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn share_zip_writes_an_archive_of_a_single_deck() {
    let dir = TempDir::new().unwrap();
    let deck = write(dir.path(), "math.md", VALID_DECK);
    let out_dir = dir.path().join("out");
    std::fs::create_dir(&out_dir).unwrap();
    let out = alix_for(
        dir.path(),
        &[
            "share",
            &deck,
            "--zip",
            "--output",
            out_dir.to_str().unwrap(),
        ],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(out_dir.join("math.zip").is_file());
    assert!(stdout(&out).contains("Wrote"), "{}", stdout(&out));
}

#[test]
fn share_zip_honors_an_explicit_output_file() {
    let dir = TempDir::new().unwrap();
    let deck = write(dir.path(), "math.md", VALID_DECK);
    let output = dir.path().join("named-export.zip");

    let out = alix_for(
        dir.path(),
        &[
            "share",
            &deck,
            "--zip",
            "--output",
            output.to_str().unwrap(),
        ],
    );

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(output.is_file(), "{} was not written", output.display());
    assert!(
        stdout(&out).contains(&output.display().to_string()),
        "stdout: {}",
        stdout(&out)
    );
}

#[cfg(unix)]
fn zip_with_symlink(path: &Path, entries: &[(&str, &str)], link: (&str, &str)) {
    use std::io::Write;
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options: zip::write::FileOptions<()> = zip::write::FileOptions::default();
    for (name, body) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(body.as_bytes()).unwrap();
    }
    writer
        .add_symlink(link.0, link.1, options)
        .expect("the archive carries the link an attacker would send");
    writer.finish().unwrap();
}

/// The CLI has its own landing flow for a folder, so the lib test for
/// `land_received` cannot prove this one.
#[cfg(unix)]
#[test]
fn receiving_refuses_an_archive_whose_payload_is_a_link() {
    let receiver = TempDir::new().unwrap();
    let receiver_root = receiver.path().join("decks");
    add_profile(receiver.path(), "main", &receiver_root);
    let elsewhere = receiver.path().join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    let archive = receiver.path().join("payload.zip");
    zip_with_symlink(&archive, &[], ("shared-decks", elsewhere.to_str().unwrap()));

    let received = alix_env(
        &["receive", archive.to_str().unwrap()],
        receiver.path(),
        &[],
    );

    assert!(
        !received.status.success(),
        "landing a link the sender chose must fail: {}",
        stderr(&received)
    );
    assert!(
        stderr(&received).contains("shared-decks"),
        "the refusal names what the archive carried: {}",
        stderr(&received)
    );
    assert!(
        !receiver.path().join("decks/shared-decks").exists(),
        "nothing lands when the archive carries a link"
    );
}

#[cfg(unix)]
#[test]
fn receiving_refuses_an_archive_carrying_a_link_inside_the_folder() {
    let receiver = TempDir::new().unwrap();
    let receiver_root = receiver.path().join("decks");
    add_profile(receiver.path(), "main", &receiver_root);
    let elsewhere = receiver.path().join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    let archive = receiver.path().join("payload.zip");
    zip_with_symlink(
        &archive,
        &[("shared-decks/decks/ok.md", VALID_DECK)],
        ("shared-decks/decks/escape", elsewhere.to_str().unwrap()),
    );

    let received = alix_env(
        &["receive", archive.to_str().unwrap()],
        receiver.path(),
        &[],
    );

    assert!(
        !received.status.success(),
        "landing a link the sender chose must fail: {}",
        stderr(&received)
    );
    assert!(
        stderr(&received).contains("decks/escape"),
        "the refusal names the entry by its place in the archive, not by a bare name: {}",
        stderr(&received)
    );
    assert!(
        !receiver.path().join("decks/shared-decks").exists(),
        "nothing lands when the archive carries a link"
    );
}

#[test]
fn a_single_deck_share_zip_restores_augmentation_without_progress_and_force_replaces_it() {
    let sender = TempDir::new().unwrap();
    let sender_decks = sender.path().join("decks");
    std::fs::create_dir(&sender_decks).unwrap();
    let deck = write(&sender_decks, "math.md", VALID_DECK);
    let mut progress = alix::state::open_store(Path::new(&deck), &sender_decks).unwrap();
    progress.get_or_insert("card-math1");
    progress.save().unwrap();
    let mut augmentation = alix::augment::AugmentCache::open_for_deck(
        &alix::deck::Deck::load(Path::new(&deck)).unwrap(),
    )
    .unwrap();
    augmentation.set_note("card-math1", "shared note".to_string(), 9);
    augmentation.save().unwrap();
    let out_dir = sender.path().join("out");
    std::fs::create_dir(&out_dir).unwrap();
    add_profile(sender.path(), "main", &sender_decks);

    let shared = alix_env(
        &[
            "share",
            &deck,
            "--zip",
            "--output",
            out_dir.to_str().unwrap(),
        ],
        sender.path(),
        &[],
    );
    assert!(shared.status.success(), "stderr: {}", stderr(&shared));

    let receiver = TempDir::new().unwrap();
    let receiver_root = receiver.path().join("decks");
    add_profile(receiver.path(), "main", &receiver_root);
    let zip = out_dir.join("math.zip");
    let received = alix_env(&["receive", zip.to_str().unwrap()], receiver.path(), &[]);
    assert!(received.status.success(), "stderr: {}", stderr(&received));
    let received_deck = receiver_root.join("math.md");
    let received_state = receiver_root;
    let received_progress = alix::state::open_store(&received_deck, &received_state).unwrap();
    assert!(received_progress.get("card-math1").is_none());
    let received_augmentation = alix::augment::AugmentCache::open_for_deck(
        &alix::deck::Deck::load(&received_deck).unwrap(),
    )
    .unwrap();
    assert_eq!(
        Some("shared note"),
        received_augmentation.note("card-math1", 9)
    );

    std::fs::write(
        &received_deck,
        "---\nformat-version: 1\nid: \"deck-mathdeck\"\n---\n## changed\nlocal\n<!-- id: card-math1 -->\n",
    )
    .unwrap();
    let mut changed_augmentation = alix::augment::AugmentCache::open_for_deck(
        &alix::deck::Deck::load(&received_deck).unwrap(),
    )
    .unwrap();
    changed_augmentation.set_note("card-math1", "local note".to_string(), 9);
    changed_augmentation.save().unwrap();

    let replaced = alix_env(
        &["receive", zip.to_str().unwrap(), "--force"],
        receiver.path(),
        &[],
    );
    assert!(replaced.status.success(), "stderr: {}", stderr(&replaced));
    assert_eq!(VALID_DECK, std::fs::read_to_string(&received_deck).unwrap());
    let received_augmentation = alix::augment::AugmentCache::open_for_deck(
        &alix::deck::Deck::load(&received_deck).unwrap(),
    )
    .unwrap();
    assert_eq!(
        Some("shared note"),
        received_augmentation.note("card-math1", 9)
    );
}

#[test]
fn share_zip_of_a_workspace_folder_strips_personal_state() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path().join("eng");
    let members = ws.join("decks");
    std::fs::create_dir_all(&members).unwrap();
    std::fs::write(ws.join("alix.toml"), "title = \"Eng\"\n").unwrap();
    write(
        &members,
        "a.md",
        "---\nformat-version: 1\nid: \"deck-a\"\n---\n## q\na\n",
    );
    std::fs::create_dir_all(ws.join(".alix/progress")).unwrap();
    write(&ws.join(".alix/progress"), "a.json", "{}");
    let out_dir = dir.path().join("out");
    std::fs::create_dir(&out_dir).unwrap();
    let out = alix_for(
        dir.path(),
        &[
            "share",
            ws.to_str().unwrap(),
            "--zip",
            "--output",
            out_dir.to_str().unwrap(),
        ],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let zip_path = out_dir.join("eng.zip");
    assert!(zip_path.is_file());

    let landed = dir.path().join("landed");
    alix::share::unzip_to(&zip_path, &landed).unwrap();
    assert!(landed.join("eng/decks/a.md").is_file());
    assert!(!landed.join("eng/.alix").exists());
}

#[test]
fn receiving_an_ordinarily_shared_plain_tree_normalizes_nested_decks() {
    let sender = TempDir::new().unwrap();
    let source = sender.path().join("shared");
    std::fs::create_dir_all(source.join("topic")).unwrap();
    write(
        &source,
        "index.md",
        "---\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n## q\na\n<!-- id: card-4jkya9q3m8z0tw5v9y2b4n6d8f -->\n",
    );
    write(
        &source.join("topic"),
        "facts.md",
        "\u{feff}---\r\nid: \"deck-8w2c7x4k1m8q3z5t0v6b2n4d9f\"\r\n---\r\n## nested \t\r\nanswer\r\n<!-- id: card-5jkya9q3m8z0tw5v9y2b4n6d8f -->\r\n",
    );
    let out_dir = sender.path().join("out");
    std::fs::create_dir(&out_dir).unwrap();
    add_profile(sender.path(), "main", sender.path());
    let shared = alix_env(
        &[
            "share",
            source.to_str().unwrap(),
            "--zip",
            "--output",
            out_dir.to_str().unwrap(),
        ],
        sender.path(),
        &[],
    );
    assert!(shared.status.success(), "stderr: {}", stderr(&shared));

    let receiver = TempDir::new().unwrap();
    let receiver_root = receiver.path().join("decks");
    add_profile(receiver.path(), "main", &receiver_root);
    let archive = out_dir.join("shared.zip");
    let received = alix_env(
        &["receive", archive.to_str().unwrap()],
        receiver.path(),
        &[],
    );

    assert!(received.status.success(), "stderr: {}", stderr(&received));
    let written = std::fs::read_to_string(receiver_root.join("shared/topic/facts.md")).unwrap();
    assert_eq!(
        alix::parser::normalize(&written),
        written,
        "a nested deck in an ordinarily shared plain folder must land in canonical bytes"
    );
}

#[test]
fn share_without_wormhole_installed_reports_the_install_hint() {
    let dir = TempDir::new().unwrap();
    let deck = write(dir.path(), "math.md", VALID_DECK);
    add_profile(dir.path(), "main", dir.path());
    let out = alix_env(
        &["share", &deck],
        dir.path(),
        &[("PATH", "/nonexistent-empty-bin")],
    );
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("is magic-wormhole installed?"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn receive_without_wormhole_installed_reports_the_install_hint() {
    let dir = TempDir::new().unwrap();
    let decks_root = dir.path().join("decks");
    add_profile(dir.path(), "main", &decks_root);
    let out = alix_env(
        &["receive", "7-fake-code-xyz"],
        dir.path(),
        &[("PATH", "/nonexistent-empty-bin")],
    );
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("is magic-wormhole installed?"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn a_missing_zip_named_code_still_uses_the_wormhole_receive_path() {
    let dir = TempDir::new().unwrap();
    let decks_root = dir.path().join("decks");
    add_profile(dir.path(), "main", &decks_root);
    let missing = dir.path().join("7-fake-code.zip");

    let out = alix_env(
        &["receive", missing.to_str().unwrap()],
        dir.path(),
        &[("PATH", "/nonexistent-empty-bin")],
    );

    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("is magic-wormhole installed?"),
        "a .zip suffix alone must not select local unzip: {}",
        stderr(&out)
    );
}

#[test]
fn receive_refuses_a_lone_workspace_manifest_and_the_profile_still_loads() {
    let home = TempDir::new().unwrap();
    let decks_root = home.path().join("decks");
    add_profile(home.path(), "main", &decks_root);
    let src = TempDir::new().unwrap();
    let manifest = write(src.path(), "alix.toml", "title = \"x\"\n");
    let zip_path = src.path().join("manifest.zip");
    alix::share::zip_to(Path::new(&manifest), &zip_path).unwrap();

    let out = alix_env(&["receive", zip_path.to_str().unwrap()], home.path(), &[]);

    assert!(
        !out.status.success() && stderr(&out).contains("is a workspace's manifest"),
        "{}{}",
        stdout(&out),
        stderr(&out)
    );
    assert!(
        !decks_root.join("alix.toml").exists(),
        "the manifest landed in the decks root"
    );
    let config = alix_env(&["config"], home.path(), &[]);
    assert!(config.status.success(), "stderr: {}", stderr(&config));
}

#[test]
fn receive_a_zip_deck_lands_in_the_profile_root() {
    let home = TempDir::new().unwrap();
    let decks_root = home.path().join("decks");
    add_profile(home.path(), "main", &decks_root);
    let src = TempDir::new().unwrap();
    let deck = write(src.path(), "math.md", VALID_DECK);
    let zip_path = src.path().join("math.zip");
    alix::share::zip_to(Path::new(&deck), &zip_path).unwrap();

    let out = alix_env(&["receive", zip_path.to_str().unwrap()], home.path(), &[]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(decks_root.join("math.md").is_file());
    assert!(
        stdout(&out).contains("shows up in the picker (`alix profile main`)")
            && !stdout(&out).contains("picker (`alix`)"),
        "{}",
        stdout(&out)
    );
}

#[test]
fn receive_a_zip_deck_normalizes_the_written_bytes() {
    let home = TempDir::new().unwrap();
    let decks_root = home.path().join("decks");
    add_profile(home.path(), "main", &decks_root);
    let source = TempDir::new().unwrap();
    let deck = write(
        source.path(),
        "facts.md",
        "\u{feff}---\r\nid: \"deck-deck1\"\r\n---\r\n## q \t\r\na\r\n<!-- id: card-card1 -->\r\n",
    );
    let zip = source.path().join("facts.zip");
    alix::share::zip_to(Path::new(&deck), &zip).unwrap();

    let out = alix_env(&["receive", zip.to_str().unwrap()], home.path(), &[]);

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let written = std::fs::read_to_string(decks_root.join("facts.md")).unwrap();
    assert_eq!(
        alix::parser::normalize(&written),
        written,
        "receive is a deck-write boundary"
    );
}

#[test]
fn receive_an_existing_deck_without_force_errors_then_force_overwrites() {
    let home = TempDir::new().unwrap();
    let decks_root = home.path().join("decks");
    add_profile(home.path(), "main", &decks_root);
    let src = TempDir::new().unwrap();
    let deck = write(src.path(), "math.md", VALID_DECK);
    let zip_path = src.path().join("math.zip");
    alix::share::zip_to(Path::new(&deck), &zip_path).unwrap();

    let first = alix_env(&["receive", zip_path.to_str().unwrap()], home.path(), &[]);
    assert!(first.status.success(), "stderr: {}", stderr(&first));

    // The same code, received again: the deck is already there.
    let second = alix_env(&["receive", zip_path.to_str().unwrap()], home.path(), &[]);
    assert!(
        !second.status.success(),
        "should refuse to clobber without --force"
    );
    assert!(
        stderr(&second).contains("pass --force to overwrite"),
        "stderr: {}",
        stderr(&second)
    );

    let third = alix_env(
        &["receive", zip_path.to_str().unwrap(), "--force"],
        home.path(),
        &[],
    );
    assert!(third.status.success(), "stderr: {}", stderr(&third));
}

#[test]
fn receive_a_zip_folder_strips_leaked_personal_files() {
    let home = TempDir::new().unwrap();
    let decks_root = home.path().join("decks");
    add_profile(home.path(), "main", &decks_root);
    let src = TempDir::new().unwrap();
    let ws = src.path().join("eng");
    std::fs::create_dir(&ws).unwrap();
    write(&ws, "a.md", "## q\na\n");
    std::fs::create_dir(ws.join(".alix")).unwrap();
    write(&ws.join(".alix"), "recent.json", "{}");
    let zip_path = src.path().join("eng.zip");
    alix::share::zip_to(&ws, &zip_path).unwrap();

    let out = alix_env(&["receive", zip_path.to_str().unwrap()], home.path(), &[]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("stripped a leaked personal file: .alix"),
        "{}",
        stdout(&out)
    );
    assert!(
        stdout(&out).contains("alix profile main"),
        "a received folder names its owning profile: {}",
        stdout(&out)
    );
    assert!(
        !stdout(&out).contains("alix /"),
        "a received folder must not print the removed path launch form: {}",
        stdout(&out)
    );
    assert!(decks_root.join("eng/a.md").is_file());
    assert!(!decks_root.join("eng/.alix").exists());
}

#[test]
fn receive_a_zip_folder_rejects_the_workspace_flag() {
    let home = TempDir::new().unwrap();
    let decks_root = home.path().join("decks");
    add_profile(home.path(), "main", &decks_root);
    let destination = decks_root.join("destination");
    std::fs::create_dir_all(destination.join("decks")).unwrap();
    std::fs::write(destination.join("alix.toml"), "").unwrap();
    let src = TempDir::new().unwrap();
    let ws = src.path().join("eng");
    std::fs::create_dir(&ws).unwrap();
    write(&ws, "a.md", "## q\na\n");
    let zip_path = src.path().join("eng.zip");
    alix::share::zip_to(&ws, &zip_path).unwrap();

    let out = alix_env(
        &[
            "receive",
            zip_path.to_str().unwrap(),
            "--workspace",
            destination.to_str().unwrap(),
        ],
        home.path(),
        &[],
    );
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("--workspace places a received deck"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn receive_a_zip_folder_refuses_to_clobber_an_existing_dest() {
    let home = TempDir::new().unwrap();
    let decks_root = home.path().join("decks");
    add_profile(home.path(), "main", &decks_root);
    let src = TempDir::new().unwrap();
    let ws = src.path().join("eng");
    std::fs::create_dir(&ws).unwrap();
    write(&ws, "a.md", "## q\na\n");
    let zip_path = src.path().join("eng.zip");
    alix::share::zip_to(&ws, &zip_path).unwrap();
    let first = alix_env(&["receive", zip_path.to_str().unwrap()], home.path(), &[]);
    assert!(first.status.success(), "stderr: {}", stderr(&first));
    let local = write(&decks_root.join("eng"), "a.md", "receiver-local\n");
    let second = alix_env(&["receive", zip_path.to_str().unwrap()], home.path(), &[]);
    assert!(!second.status.success());
    assert!(
        stderr(&second).contains("already exists — move it aside first"),
        "stderr: {}",
        stderr(&second)
    );
    assert_eq!("receiver-local\n", std::fs::read_to_string(local).unwrap());
}

// ── `deck generate`: trace stub / suggest / explore trace with a fake backend

#[test]
fn an_unowned_trace_deck_is_refused_and_left_byte_identical() {
    let home = TempDir::new().unwrap();
    let owned = home.path().join("owned");
    std::fs::create_dir(&owned).unwrap();
    let outside = TempDir::new().unwrap();
    write(outside.path(), "notes.md", "some source material\n");
    let stub = write(
        outside.path(),
        "trace.md",
        "---\ntrace: how it works\ncite:\n  - src: .\n---\n",
    );
    let original = std::fs::read_to_string(&stub).unwrap();
    let cli = fake_claude(
        home.path(),
        "## checkpoint one\nsome point\n<!-- at: src:notes.md:1 -->\n",
    );
    install_profile_fixture(
        home.path(),
        "main",
        &owned,
        &format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n"),
    );

    let out = raw_alix_env(&["deck", "generate", &stub, "--yes"], home.path(), &[]);

    assert!(!out.status.success(), "stdout: {}", stdout(&out));
    assert!(
        stderr(&out).contains("is not inside any profile's decks root"),
        "stderr: {}",
        stderr(&out)
    );
    assert_eq!(original, std::fs::read_to_string(stub).unwrap());
}

#[test]
fn generate_trace_accepts_an_outside_input_from_an_owned_current_folder() {
    let home = TempDir::new().unwrap();
    let owned = home.path().join("owned");
    std::fs::create_dir(&owned).unwrap();
    let outside = TempDir::new().unwrap();
    let source = write(outside.path(), "notes.md", "some source material\n");
    let cli = fake_claude(
        home.path(),
        "## what it is\nsome point\n<!-- at: src:notes.md:1 -->\n",
    );
    install_profile_fixture(
        home.path(),
        "main",
        &owned,
        &format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n"),
    );
    let out = alix_in(
        &owned,
        home.path(),
        &[
            "deck", "generate", &source, "--trace", "--output", "trace.md",
        ],
    );

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(owned.join("trace.md").is_file());
}

#[test]
fn generate_builds_checkpoints_into_an_existing_trace_stub() {
    let dir = TempDir::new().unwrap();
    write(dir.path(), "notes.md", "some source material\n");
    let stub = write(
        dir.path(),
        "t.md",
        "---\ntrace: how it works\ncite:\n  - src: .\n---\n",
    );
    let cli = fake_claude(
        dir.path(),
        "## checkpoint one\nsome point\n<!-- at: src:notes.md:1 -->\n",
    );
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(dir.path(), &settings, &["deck", "generate", &stub, "--yes"]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("Wrote 1 checkpoints"),
        "{}",
        stdout(&out)
    );
    assert!(
        stdout(&out).contains("run `alix profile main`") && !stdout(&out).contains("run `alix`"),
        "{}",
        stdout(&out)
    );
    let rewritten = std::fs::read_to_string(&stub).unwrap();
    assert!(rewritten.contains("trace: how it works"), "{rewritten}");
    assert!(rewritten.contains("checkpoint one"), "{rewritten}");
    assert_eq!(
        1,
        rewritten.matches("  - src:").count(),
        "the build reuses the declared root: {rewritten}"
    );
    assert!(
        rewritten.contains("<!-- at: src:notes.md:1 fingerprint: "),
        "the keyed locator resolves and is stamped: {rewritten}"
    );
}

#[test]
fn a_generated_deck_ending_in_a_code_block_keeps_its_closing_fence_and_initializes() {
    let dir = TempDir::new().unwrap();
    let decks = dir.path().join("decks");
    std::fs::create_dir_all(&decks).unwrap();
    let cli = fake_claude(
        dir.path(),
        "## Which line binds x?\nThis one:\n```rust\nlet x = 1;\n```\n",
    );
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        &decks,
        &settings,
        &[
            "deck",
            "generate",
            "https://example.invalid/page",
            "--output",
            "fenced",
            "--yes",
        ],
    );
    assert!(out.status.success(), "generate: {}", stderr(&out));
    let deck = std::fs::read_to_string(decks.join("fenced.md")).unwrap();
    assert!(
        deck.contains("let x = 1;\n```\n"),
        "the closing fence survives: {deck}"
    );
    assert!(
        deck.contains("<!-- id: card-"),
        "the deck initialized: {deck}"
    );
}

#[test]
fn a_trace_build_without_a_cite_root_is_refused_before_the_backend() {
    let dir = TempDir::new().unwrap();
    let stub = write(dir.path(), "t.md", "---\ntrace: how it works\n---\n");
    let called = dir.path().join("called");
    let cli = write(
        dir.path(),
        "fake-claude",
        &format!("#!/bin/sh\ntouch {}\ncat >/dev/null\n", called.display()),
    );
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let original = std::fs::read_to_string(&stub).unwrap();

    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(dir.path(), &settings, &["deck", "generate", &stub, "--yes"]);

    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("declares no `cite:` root to trace"),
        "stderr: {}",
        stderr(&out)
    );
    assert!(
        !called.exists(),
        "the refusal comes before any backend call"
    );
    assert_eq!(original, std::fs::read_to_string(&stub).unwrap());
}

#[test]
fn a_member_trace_build_takes_the_first_local_root_from_the_manifest() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::create_dir_all(ws.join("repo/crates/core")).unwrap();
    write(&ws.join("repo/crates/core"), "lib.rs", "fn one() {}\n");
    write(&ws, "alix.toml", "[cite]\ncode = \"repo\"\n");
    let stub = write(&ws.join("decks"), "t.md", "---\ntrace: how it works\n---\n");
    let request = dir.path().join("request.txt");
    let reply = write(
        dir.path(),
        "reply.txt",
        "## checkpoint one\nsome point\n<!-- at: code:crates/core/lib.rs:1 -->\n",
    );
    let cli = write(
        dir.path(),
        "fake-claude",
        &format!("#!/bin/sh\ncat > {}\ncat {reply}\n", request.display()),
    );
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(dir.path(), &settings, &["deck", "generate", &stub, "--yes"]);

    assert!(out.status.success(), "{}", stderr(&out));
    let built = std::fs::read_to_string(&stub).unwrap();
    assert!(!built.contains("cite:"), "no `src` is declared: {built}");
    assert!(
        std::fs::read_to_string(&request)
            .unwrap()
            .contains("`code:<file>:start-end`"),
        "the prompt cites under the first local root's key"
    );
}

fn passage_echoing_claude(dir: &Path, reply: &str) -> (String, PathBuf) {
    let reply = write(dir, "passage-reply.txt", reply);
    let request = dir.join("request.txt");
    let cli = write(
        dir,
        "fake-claude",
        &format!(
            "#!/bin/sh\ncat > {request}\ntoken=$(grep -o 'PASSAGE [0-9a-z]\\{{26\\}}' {request} | head -n 1 | cut -d' ' -f2)\nsed \"s/TOKEN/$token/g\" {reply}\n",
            request = request.display()
        ),
    );
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    (cli, request)
}

fn url_trace_member(dir: &Path) -> (PathBuf, String) {
    let ws = dir.join("ws");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    write(&ws, "alix.toml", "");
    let stub = write(
        &ws.join("decks"),
        "t.md",
        "---\ntrace: how a guard gates the body\ncite:\n  - src: \"https://example.com/guide\"\n---\n",
    );
    (ws, stub)
}

#[test]
fn a_url_trace_build_freezes_each_passage_verbatim_under_the_src_root() {
    let dir = TempDir::new().unwrap();
    let (ws, stub) = url_trace_member(dir.path());
    let first = "The guard runs before the body.\n\n```text\n## not a card\n```\n> quoted line\nEND PASSAGE someothertoken\n";
    let second = "Only then does the body run.\n";
    let (cli, request) = passage_echoing_claude(
        dir.path(),
        &format!(
            "Here is the trace:\n## What happens before the body runs?\nthe guard is checked first\n<!-- at: src -->\nPASSAGE TOKEN\n{first}END PASSAGE TOKEN\n> [!NOTE]\n> guards come first\n\n## And after the guard passes?\nthe body runs\n<!-- at: src -->\nPASSAGE TOKEN\n{second}END PASSAGE TOKEN\n"
        ),
    );
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(dir.path(), &settings, &["deck", "generate", &stub, "--yes"]);
    let built = std::fs::read_to_string(&stub).unwrap();
    assert!(
        out.status.success(),
        "step build: exit {:?}\nstderr: {}\ndeck:\n{built}",
        out.status.code(),
        stderr(&out)
    );
    assert!(
        std::fs::read_to_string(&request)
            .unwrap()
            .contains("END PASSAGE "),
        "step prompt: the prompt teaches the passage markers"
    );
    assert!(
        built.contains("cite:\n  - src: \"https://example.com/guide\"\n"),
        "step cite: the url is declared as the `src` root: {built}"
    );
    assert!(
        !built.contains("PASSAGE"),
        "step cut: no marker line survives: {built}"
    );
    let deck = alix::deck::Deck::load(Path::new(&stub)).unwrap();
    let deck_id = deck.deck_token.clone().unwrap();
    for (label, passage) in [("first", first), ("second", second)] {
        let object = alix::assets::object_name(passage.as_bytes(), "txt");
        assert!(
            built.contains(&format!(" asset: {object} -->")),
            "step {label} locator names its object {object}: {built}"
        );
        assert_eq!(
            passage,
            std::fs::read_to_string(ws.join("assets").join(&deck_id).join(&object)).unwrap(),
            "step {label} object holds the exact passage bytes"
        );
    }
    assert_eq!(
        2,
        built.matches("<!-- at: src fingerprint: ").count(),
        "step fingerprint: each passage locator is fingerprinted: {built}"
    );
    let doctor = alix(&["doctor", &stub]);
    assert!(
        doctor.status.success(),
        "step doctor: {}{}",
        stdout(&doctor),
        stderr(&doctor)
    );

    std::fs::remove_dir_all(ws.join("assets")).unwrap();
    let out = alix_for_with_settings(
        dir.path(),
        &settings,
        &["deck", "generate", &stub, "--yes", "--force"],
    );
    let rebuilt = std::fs::read_to_string(&stub).unwrap();
    assert!(
        out.status.success(),
        "step rebuild: {}\ndeck:\n{rebuilt}",
        stderr(&out)
    );
    assert_eq!(
        1,
        rebuilt.matches("  - src:").count(),
        "step rebuild: the deck's own `src` names the url, so it is reused: {rebuilt}"
    );
    let rebuilt_id = alix::deck::Deck::load(Path::new(&stub))
        .unwrap()
        .deck_token
        .unwrap();
    for passage in [first, second] {
        let object = alix::assets::object_name(passage.as_bytes(), "txt");
        assert!(
            ws.join("assets").join(&rebuilt_id).join(&object).is_file(),
            "step rebuild: {object} is written again"
        );
    }
}

#[test]
fn a_url_trace_build_with_an_altered_passage_token_fails_naming_the_card_and_writes_nothing() {
    let dir = TempDir::new().unwrap();
    let (ws, stub) = url_trace_member(dir.path());
    let original = std::fs::read_to_string(&stub).unwrap();
    let (cli, _) = passage_echoing_claude(
        dir.path(),
        "## What happens before the body runs?\nthe guard is checked first\n<!-- at: src -->\nPASSAGE TOKEN\nThe guard runs first.\nEND PASSAGE TOKEN\n\n## And after the guard passes?\nthe body runs\n<!-- at: src -->\nPASSAGE TOKEN\nThe body runs.\nEND PASSAGE TOKEX\n",
    );
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(dir.path(), &settings, &["deck", "generate", &stub, "--yes"]);

    assert!(!out.status.success(), "the build fails");
    assert!(
        stderr(&out).contains("And after the guard passes?"),
        "the error names the card: {}",
        stderr(&out)
    );
    assert_eq!(original, std::fs::read_to_string(&stub).unwrap());
    assert!(!ws.join("assets").exists(), "no object is written");
}

#[test]
fn a_url_trace_build_outside_a_workspace_is_refused_before_the_backend() {
    let dir = TempDir::new().unwrap();
    let stub = write(
        dir.path(),
        "t.md",
        "---\ntrace: how a guard gates the body\ncite:\n  - src: \"https://example.com/guide\"\n---\n",
    );
    let called = dir.path().join("called");
    let cli = write(
        dir.path(),
        "fake-claude",
        &format!("#!/bin/sh\ntouch {}\ncat >/dev/null\n", called.display()),
    );
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(dir.path(), &settings, &["deck", "generate", &stub, "--yes"]);

    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("only a workspace member"),
        "stderr: {}",
        stderr(&out)
    );
    assert!(
        !called.exists(),
        "the refusal comes before any backend call"
    );
}

#[test]
fn a_local_facts_deck_declares_its_input_folder_as_the_src_root_and_its_locator_resolves() {
    let dir = TempDir::new().unwrap();
    let docs = dir.path().join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    write(&docs, "notes.md", "first line\nsecond line\n");
    let decks = dir.path().join("decks");
    std::fs::create_dir_all(&decks).unwrap();
    let (cli, request) = passage_echoing_claude(
        dir.path(),
        "---\nchoices: single\n---\n## What is the second line?\nsecond line\n<!-- at: src:notes.md:2 -->\n",
    );
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        &decks,
        &settings,
        &[
            "deck",
            "generate",
            docs.join("notes.md").to_str().unwrap(),
            "--yes",
        ],
    );

    let deck = std::fs::read_to_string(decks.join("notes.md")).unwrap_or_default();
    assert!(
        out.status.success(),
        "stderr: {}\ndeck:\n{deck}",
        stderr(&out)
    );
    let root = docs.canonicalize().unwrap();
    assert!(
        deck.contains(&format!("cite:\n  - src: \"{}\"\n", root.display())),
        "the input's folder is the `src` root: {deck}"
    );
    assert!(
        deck.contains("<!-- at: src:notes.md:2 fingerprint: "),
        "the keyed locator resolves and is stamped: {deck}"
    );
    assert!(
        std::fs::read_to_string(&request)
            .unwrap()
            .contains("`src:<file>:start-end`"),
        "the prompt teaches the keyed locator"
    );
}

#[test]
fn a_member_facts_deck_reuses_the_manifest_key_holding_its_input_and_quotes_a_spaced_prefix() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::create_dir_all(ws.join("repo/my dir")).unwrap();
    write(&ws.join("repo/my dir"), "lib.rs", "fn one() {}\n");
    write(&ws, "alix.toml", "[cite]\ncode = \"repo\"\n");
    let (cli, request) = passage_echoing_claude(
        dir.path(),
        "---\nchoices: single\n---\n# Lib\n\n## What does lib.rs define?\none\n<!-- at: code:\"my dir/lib.rs\":1 -->\n=== sources ===\n[{\"topic\": \"Lib\", \"sources\": [{\"path\": \"lib.rs\"}]}]\n",
    );
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        &ws,
        &settings,
        &[
            "deck",
            "generate",
            ws.join("repo/my dir").to_str().unwrap(),
            "--into",
            ws.to_str().unwrap(),
            "--output",
            "gen",
            "--yes",
        ],
    );

    let deck = std::fs::read_to_string(ws.join("decks/gen.md")).unwrap_or_default();
    assert!(
        out.status.success(),
        "stderr: {}\ndeck:\n{deck}",
        stderr(&out)
    );
    assert!(!deck.contains("cite:"), "no `src` is declared: {deck}");
    assert!(
        deck.contains("<!-- at: code:\"my dir/lib.rs\":1 fingerprint: "),
        "the reused key's locator freezes: {deck}"
    );
    assert!(
        std::fs::read_to_string(&request)
            .unwrap()
            .contains("`code:\"my dir/<file>\":start-end`"),
        "the prompt quotes a prefix containing a space"
    );
    let deck_id = alix::parser::read_deck_identity(&ws.join("decks/gen.md"))
        .unwrap()
        .unwrap();
    let manifest = std::fs::read_to_string(ws.join("sources").join(&deck_id).join("manifest.toml"))
        .unwrap_or_default();
    assert!(
        manifest.contains("path = \"code:my dir/lib.rs\""),
        "the returned file is frozen under the reused key: {manifest}"
    );
}

#[test]
fn a_member_facts_deck_refuses_an_input_outside_every_root_while_src_is_taken() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::create_dir_all(ws.join("elsewhere")).unwrap();
    std::fs::create_dir_all(ws.join("input")).unwrap();
    write(&ws.join("input"), "notes.md", "a line\n");
    write(&ws, "alix.toml", "[cite]\nsrc = \"elsewhere\"\n");
    let called = dir.path().join("called");
    let cli = write(
        dir.path(),
        "fake-claude",
        &format!("#!/bin/sh\ntouch {}\ncat >/dev/null\n", called.display()),
    );
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        &ws,
        &settings,
        &[
            "deck",
            "generate",
            ws.join("input").to_str().unwrap(),
            "--into",
            ws.to_str().unwrap(),
            "--yes",
        ],
    );

    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("outside every `cite:` root"),
        "stderr: {}",
        stderr(&out)
    );
    assert!(
        !called.exists(),
        "the refusal comes before any backend call"
    );
}

#[test]
fn generate_refuses_to_rebuild_trace_checkpoints_without_force() {
    let dir = TempDir::new().unwrap();
    let stub = write(
        dir.path(),
        "t.md",
        "---\ntrace: how it works\ncite:\n  - src: .\n---\n## old checkpoint\nold point\n<!-- at: src:notes.md:1 -->\n<!-- id: card-c1 -->\n",
    );
    let original = std::fs::read_to_string(&stub).unwrap();

    let out = alix_for(dir.path(), &["deck", "generate", &stub]);

    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("already has checkpoints"),
        "stderr: {}",
        stderr(&out)
    );
    assert_eq!(original, std::fs::read_to_string(&stub).unwrap());
    assert!(!dir.path().join("t.md.bak").exists());
}

#[test]
fn generate_trace_plan_prints_the_suggestion_menu() {
    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    write(dir.path(), "notes.md", "some source material\n");
    let cli = fake_claude(dir.path(), "1. [trace] how X becomes Y\n   source: .\n");
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    install_profile_fixture(home.path(), "main", dir.path(), &settings);
    let out = alix_in(
        dir.path(),
        home.path(),
        &[
            "deck",
            "generate",
            dir.path().to_str().unwrap(),
            "--trace",
            "--plan",
        ],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(stdout(&out).contains("how X becomes Y"), "{}", stdout(&out));
    assert!(
        stdout(&out).contains("Paste a suggestion into a new deck"),
        "{}",
        stdout(&out)
    );
}

#[test]
fn generate_trace_writes_an_explore_deck() {
    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    write(dir.path(), "notes.md", "some source material\n");
    let cli = fake_claude(
        dir.path(),
        "## what it is\nsome point\n<!-- at: src:notes.md:1 -->\n",
    );
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    install_profile_fixture(home.path(), "main", dir.path(), &settings);
    let out_path = dir.path().join("trace.md");
    let out = alix_in(
        dir.path(),
        home.path(),
        &[
            "deck",
            "generate",
            dir.path().to_str().unwrap(),
            "--trace",
            "--output",
            out_path.to_str().unwrap(),
        ],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("run `alix profile main`") && !stdout(&out).contains("run `alix`"),
        "{}",
        stdout(&out)
    );
    let text = std::fs::read_to_string(&out_path).unwrap();
    assert!(text.contains("trace: \"exploring"), "{text}");
    assert!(text.contains("what it is"), "{text}");
    let root = dir.path().canonicalize().unwrap();
    assert!(
        text.contains(&format!("cite:\n  - src: \"{}\"\n", root.display())),
        "the explore trace declares its input as the `src` root: {text}"
    );
    assert!(
        !stderr(&out).contains("does not parse"),
        "the explore trace parses: {}",
        stderr(&out)
    );
}

#[test]
fn generate_trace_output_cannot_escape_the_owned_folder() {
    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    let decks = dir.path().join("decks");
    std::fs::create_dir_all(&decks).unwrap();
    write(&decks, "notes.md", "some source material\n");
    let cli = fake_claude(
        dir.path(),
        "## what it is\nsome point\n<!-- at: src:notes.md:1 -->\n",
    );
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    install_profile_fixture(home.path(), "main", &decks, &settings);

    let sub = decks.join("sub");
    std::fs::create_dir(&sub).unwrap();
    let out = alix_in(
        &sub,
        home.path(),
        &["deck", "generate", decks.to_str().unwrap(), "--trace"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(sub.join("explore.md").is_file());
    assert!(!decks.join("explore.md").is_file());

    let out = alix_in(
        &sub,
        home.path(),
        &[
            "deck",
            "generate",
            decks.to_str().unwrap(),
            "--trace",
            "-o",
            "../root-trace.md",
        ],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(decks.join("root-trace.md").is_file());

    let plain_escape = dir.path().join("plain-escaped.md");
    let out = alix_in(
        &sub,
        home.path(),
        &[
            "deck",
            "generate",
            decks.to_str().unwrap(),
            "--trace",
            "-o",
            "../../plain-escaped.md",
        ],
    );
    assert!(!out.status.success(), "plain escape unexpectedly succeeded");
    assert!(
        !plain_escape.exists(),
        "plain escape wrote outside the root"
    );

    let workspace = decks.join("ws");
    std::fs::create_dir_all(workspace.join("decks")).unwrap();
    write(&workspace, "alix.toml", "");
    let into_escape = dir.path().join("into-escaped.md");
    let out = alix_in(
        &decks,
        home.path(),
        &[
            "deck",
            "generate",
            decks.to_str().unwrap(),
            "--trace",
            "--into",
            workspace.to_str().unwrap(),
            "-o",
            "../../../into-escaped.md",
        ],
    );
    assert!(
        !out.status.success(),
        "--into escape unexpectedly succeeded"
    );
    assert!(
        !into_escape.exists(),
        "--into escape wrote outside the root"
    );
}

#[test]
fn generate_trace_refuses_to_clobber_an_existing_output() {
    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    write(dir.path(), "notes.md", "some source material\n");
    let cli = fake_claude(
        dir.path(),
        "## what it is\nsome point\n<!-- at: src:notes.md:1 -->\n",
    );
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    install_profile_fixture(home.path(), "main", dir.path(), &settings);
    let out_path = dir.path().join("trace.md");
    write(dir.path(), "trace.md", "already here\n");
    let out = alix_in(
        dir.path(),
        home.path(),
        &[
            "deck",
            "generate",
            dir.path().to_str().unwrap(),
            "--trace",
            "--output",
            out_path.to_str().unwrap(),
        ],
    );
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("already exists; pass --force to overwrite"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn ordinary_text_and_markdown_files_never_enter_trace_building() {
    for (name, source_text) in [
        ("trace-shaped.txt", "---\ntrace: how it works\n---\n"),
        (
            "ordinary.md",
            "---\nformat-version: 1\nid: deck-source\n---\n## Source question\nSource answer\n<!-- id: card-source1 -->\n",
        ),
    ] {
        let dir = TempDir::new().unwrap();
        let source = write(dir.path(), name, source_text);
        let cli = fake_claude(dir.path(), "## Generated question\nGenerated answer\n");
        let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
        let out = alix_for_with_settings(
            dir.path(),
            &settings,
            &["deck", "generate", &source, "--print"],
        );

        assert!(out.status.success(), "{name}: {}", stderr(&out));
        let root = dir.path().canonicalize().unwrap();
        assert_eq!(
            format!(
                "---\ncite:\n  - src: \"{}\"\n---\n\n## Generated question\nGenerated answer\n",
                root.display()
            ),
            stdout(&out),
            "{name}"
        );
        assert_eq!(source_text, std::fs::read_to_string(source).unwrap());
    }
}

// ── `deck generate`: a single deck from a URL/file source, fake backend ────

#[test]
fn generate_rejects_an_invalid_link_before_the_backend() {
    let dir = TempDir::new().unwrap();
    let cli = fake_claude(dir.path(), "## Generated Q\nGenerated A\n");
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        dir.path(),
        &settings,
        &[
            "deck",
            "generate",
            "https://example.org/page",
            "--link",
            "not-a-url",
            "--print",
        ],
    );

    assert!(!out.status.success(), "stdout: {}", stdout(&out));
    assert!(
        stderr(&out).contains("`--link` must be an http or https URL: `not-a-url`"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn generate_single_deck_writes_a_deck_file() {
    let dir = TempDir::new().unwrap();
    let cli = fake_claude(dir.path(), "## Generated Q\nGenerated A\n");
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        &ws,
        &settings,
        &[
            "deck",
            "generate",
            "https://example.org/page",
            "--into",
            ws.to_str().unwrap(),
            "--output",
            "gen",
        ],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("Wrote 1 cards to"),
        "{}",
        stdout(&out)
    );
    assert!(ws.join("decks/gen.md").is_file());
}

#[test]
fn generate_keeps_and_warns_about_a_deck_over_max_cards() {
    let dir = TempDir::new().unwrap();
    let cli = fake_claude(dir.path(), "## Q1\nA1\n\n## Q2\nA2\n");
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    let settings =
        format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n\n[generate]\nmax_cards = 1\n");
    let out = alix_for_with_settings(
        &ws,
        &settings,
        &[
            "deck",
            "generate",
            "https://example.org/page",
            "--into",
            ws.to_str().unwrap(),
            "--output",
            "gen",
        ],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stderr(&out).contains("above the configured max_cards = 1"),
        "soft-ceiling warning missing: {}",
        stderr(&out)
    );
    assert!(
        stdout(&out).contains("Wrote 2 cards to"),
        "all cards must be kept: {}",
        stdout(&out)
    );
}

#[test]
fn generate_does_not_warn_when_card_count_equals_the_soft_maximum() {
    let dir = TempDir::new().unwrap();
    let cli = fake_claude(dir.path(), "## Generated Q\nGenerated A\n");
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        dir.path(),
        &settings,
        &[
            "deck",
            "generate",
            "https://example.org/page",
            "--cards",
            "1",
            "--print",
        ],
    );

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        !stderr(&out).contains("above the configured max_cards"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn either_review_switch_independently_runs_the_second_generation_pass() {
    for (cli_review, config_review) in [(true, false), (false, true)] {
        let dir = TempDir::new().unwrap();
        let (cli, calls) = fake_reviewing_claude(dir.path());
        let settings = format!(
            "[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n\
             [generate]\nreview = {config_review}\n"
        );
        let mut args = vec!["deck", "generate", "https://example.org/page", "--print"];
        if cli_review {
            args.push("--review");
        }

        let out = alix_for_with_settings(dir.path(), &settings, &args);

        assert!(
            out.status.success(),
            "cli={cli_review}, config={config_review}: {}",
            stderr(&out)
        );
        assert_eq!(
            "## Reviewed question\nReviewed answer\n",
            stdout(&out),
            "cli={cli_review}, config={config_review}"
        );
        assert_eq!(
            2,
            std::fs::read_to_string(&calls).unwrap().lines().count(),
            "cli={cli_review}, config={config_review}"
        );
    }
}

#[test]
fn folder_generation_refuses_when_the_model_omits_a_deck_topic_from_its_sources_list() {
    let dir = TempDir::new().unwrap();
    let source = dir.path().join("source");
    std::fs::create_dir_all(&source).unwrap();
    write(&source, "a.md", "alpha evidence\n");
    write(&source, "b.md", "beta evidence\n");
    let reply = "# Alpha\n\n## Alpha?\nAlpha.\n\n# Beta\n\n## Beta?\nBeta.\n\n=== sources ===\n[{\"topic\":\"Alpha\",\"sources\":[{\"path\":\"a.md\"}]}]\n";
    let cli = fake_claude(dir.path(), reply);
    let workspace = dir.path().join("workspace");
    std::fs::create_dir_all(workspace.join("decks")).unwrap();
    std::fs::write(workspace.join("alix.toml"), "").unwrap();

    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        &workspace,
        &settings,
        &[
            "deck",
            "generate",
            source.to_str().unwrap(),
            "--into",
            workspace.to_str().unwrap(),
            "--output",
            "partial",
        ],
    );

    assert!(
        !out.status.success(),
        "a local folder deck must not persist with an omitted topic left unsourced: stdout: {} stderr: {}",
        stdout(&out),
        stderr(&out)
    );
    assert!(
        !workspace.join("decks/partial.md").exists(),
        "the incomplete source map must be refused before placement"
    );
}

#[test]
fn a_single_file_given_relative_binds_when_the_reply_names_it_relative_or_with_a_dot() {
    let dir = TempDir::new().unwrap();
    let source = dir.path().join("source");
    std::fs::create_dir_all(&source).unwrap();
    write(&source, "notes.md", "first line\nsecond line\n");
    let reply = "# Notes\n\n## First?\nFirst line.\n\n=== sources ===\n[{\"topic\":\"Notes\",\"sources\":[{\"path\":\"./notes.md\",\"lines\":\"1\"}]}]\n";
    let cli = fake_claude(dir.path(), reply);
    let workspace = dir.path().join("workspace");
    std::fs::create_dir_all(workspace.join("decks")).unwrap();
    std::fs::write(workspace.join("alix.toml"), "").unwrap();
    let home = TempDir::new().unwrap();
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    install_profile_fixture(home.path(), "main", &workspace, &settings);

    let out = alix_in(
        &source,
        home.path(),
        &[
            "deck",
            "generate",
            "notes.md",
            "--into",
            workspace.to_str().unwrap(),
            "--output",
            "notes",
        ],
    );

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let deck = alix::deck::Deck::load(workspace.join("decks/notes.md")).unwrap();
    let topic = deck.topic_ids()[1].clone().unwrap();
    let sources = alix::sources::load_verified(&workspace, deck.deck_token.as_deref().unwrap())
        .unwrap()
        .unwrap();
    let rows: Vec<(String, Vec<String>)> = sources
        .manifest
        .sources
        .values()
        .map(|row| (row.path.clone(), row.bound_to.clone()))
        .collect();
    assert_eq!(
        vec![("src:notes.md".to_string(), vec![format!("1|{topic}")])],
        rows,
        "the one file freezes once, bound to the topic with the named line"
    );
}

const REVIEWED_DRAFT: &str = "# Alpha\n\n## Alpha?\nAlpha.\n<!-- at: src:a.md:1 -->\n\n# Beta\n\n## Beta?\nBeta.\n<!-- at: src:b.md:1 -->\n\n=== sources ===\n[{\"topic\":\"Alpha\",\"sources\":[{\"path\":\"a.md\"}]},{\"topic\":\"Beta\",\"sources\":[{\"path\":\"b.md\"}]}]\n";
const REVIEWED_SWAP: &str = "# Alpha\n\n## Beta moved here?\nBeta.\n<!-- at: src:b.md:1 -->\n\n# Beta\n\n## Alpha moved here?\nAlpha.\n<!-- at: src:a.md:1 -->\n";

#[test]
fn a_reviewed_folder_generation_whose_review_lists_no_sources_writes_nothing() {
    let dir = TempDir::new().unwrap();
    let source = dir.path().join("source");
    std::fs::create_dir_all(&source).unwrap();
    write(&source, "a.md", "alpha evidence\n");
    write(&source, "b.md", "beta evidence\n");
    let cli = fake_two_reply_claude(dir.path(), REVIEWED_DRAFT, REVIEWED_SWAP);
    let workspace = dir.path().join("workspace");
    std::fs::create_dir_all(workspace.join("decks")).unwrap();
    std::fs::write(workspace.join("alix.toml"), "").unwrap();

    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        &workspace,
        &settings,
        &[
            "deck",
            "generate",
            source.to_str().unwrap(),
            "--review",
            "--into",
            workspace.to_str().unwrap(),
            "--output",
            "reviewed",
        ],
    );

    assert!(!out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stderr(&out).contains("=== sources ==="),
        "the refusal names the missing list: {}",
        stderr(&out)
    );
    assert!(!workspace.join("decks/reviewed.md").exists());
    assert!(!workspace.join("sources").exists());
}

#[test]
fn reviewed_folder_generation_binds_sources_to_the_final_card_topics() {
    let dir = TempDir::new().unwrap();
    let source = dir.path().join("source");
    std::fs::create_dir_all(&source).unwrap();
    write(&source, "a.md", "alpha evidence\n");
    write(&source, "b.md", "beta evidence\n");
    let reviewed = format!(
        "{REVIEWED_SWAP}=== sources ===\n[{{\"topic\":\"Alpha\",\"sources\":[{{\"path\":\"b.md\"}}]}},{{\"topic\":\"Beta\",\"sources\":[{{\"path\":\"a.md\"}}]}}]\n"
    );
    let cli = fake_two_reply_claude(dir.path(), REVIEWED_DRAFT, &reviewed);
    let workspace = dir.path().join("workspace");
    std::fs::create_dir_all(workspace.join("decks")).unwrap();
    std::fs::write(workspace.join("alix.toml"), "").unwrap();

    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        &workspace,
        &settings,
        &[
            "deck",
            "generate",
            source.to_str().unwrap(),
            "--review",
            "--into",
            workspace.to_str().unwrap(),
            "--output",
            "reviewed",
        ],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));

    let deck = alix::deck::Deck::load(workspace.join("decks/reviewed.md")).unwrap();
    let ids = deck.topic_ids();
    let topic_id = |heading: &str| {
        deck.topics
            .iter()
            .zip(&ids)
            .find(|(topic, _)| topic.heading.as_deref() == Some(heading))
            .and_then(|(_, id)| id.clone())
            .unwrap()
    };
    let alpha = topic_id("Alpha");
    let beta = topic_id("Beta");
    let sources = alix::sources::load_verified(&workspace, deck.deck_token.as_deref().unwrap())
        .unwrap()
        .unwrap();
    let bound_to = |path: &str| {
        sources
            .manifest
            .sources
            .values()
            .find(|row| row.path == path)
            .unwrap()
            .bound_to
            .clone()
    };
    assert_eq!(
        vec![beta],
        bound_to("src:a.md"),
        "the final Alpha card cites b.md and the final Beta card cites a.md"
    );
    assert_eq!(vec![alpha], bound_to("src:b.md"));
}

#[test]
fn a_forced_generation_keeps_the_replaced_decks_sources_while_its_backup_exists() {
    for (row, replacement_input) in [
        ("sourced", None),
        ("unsourced", Some("https://example.com/replacement")),
    ] {
        let dir = TempDir::new().unwrap();
        let source = dir.path().join("source");
        std::fs::create_dir_all(&source).unwrap();
        write(&source, "a.md", "alpha evidence\n");
        let reply = "# Alpha\n\n## Alpha?\nAlpha.\n\n=== sources ===\n[{\"topic\":\"Alpha\",\"sources\":[{\"path\":\"a.md\"}]}]\n";
        let cli = fake_claude(dir.path(), reply);
        let workspace = dir.path().join("workspace");
        std::fs::create_dir_all(workspace.join("decks")).unwrap();
        std::fs::write(workspace.join("alix.toml"), "").unwrap();
        let deck = workspace.join("decks/forced.md");
        let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
        let run = |args: &[&str]| alix_for_with_settings(&workspace, &settings, args);
        let args = [
            "deck",
            "generate",
            source.to_str().unwrap(),
            "--into",
            workspace.to_str().unwrap(),
            "--output",
            "forced",
        ];
        let mut forced = args.to_vec();
        if let Some(input) = replacement_input {
            forced[2] = input;
        }
        forced.push("--force");
        let deck_id = || alix::deck::Deck::load(&deck).unwrap().deck_token.unwrap();
        let restore = |step: &str| {
            let out = run(&["deck", "restore", deck.to_str().unwrap()]);
            assert!(out.status.success(), "{row} / {step}: {}", stderr(&out));
        };

        let first = run(&args);
        assert!(first.status.success(), "{row} / first: {}", stderr(&first));
        let original = deck_id();
        let original_sources = workspace.join("sources").join(&original);
        assert!(
            original_sources.is_dir(),
            "{row}: fixture: the first deck is sourced"
        );

        let second = run(&forced);
        assert!(
            second.status.success(),
            "{row} / second: {}",
            stderr(&second)
        );
        let replacement = deck_id();
        assert_ne!(original, replacement, "{row}: the replacement has a new id");
        assert!(
            original_sources.is_dir(),
            "{row} / after the forced replace: the replaced deck's sources stay for its backup"
        );

        restore("restore");
        assert_eq!(
            original,
            deck_id(),
            "{row} / restore: the original deck is live again"
        );
        let restored = alix::deck::Deck::load(&deck).unwrap();
        let topics: Vec<String> = restored.topic_ids().into_iter().flatten().collect();
        let sources = alix::sources::load_verified(&workspace, &original)
            .unwrap_or_else(|error| {
                panic!("{row} / restore: the old exam material verifies: {error}")
            })
            .unwrap_or_else(|| panic!("{row} / restore: the old exam material is present"));
        assert!(
            !sources.manifest.sources.is_empty()
                && sources
                    .manifest
                    .sources
                    .values()
                    .flat_map(|row| &row.bound_to)
                    .all(|topic| topics.contains(topic)),
            "{row} / restore: every source binds a topic of the restored deck: {topics:?} {:?}",
            sources.manifest.sources
        );

        restore("restore back");
        assert_eq!(
            replacement,
            deck_id(),
            "{row} / restore back: the replacement is live again"
        );
        let third = run(&forced);
        assert!(third.status.success(), "{row} / third: {}", stderr(&third));
        assert!(
            !original_sources.exists(),
            "{row} / third forced replace: the overwritten backup's sources go with it"
        );
        if row == "sourced" {
            assert!(
                workspace.join("sources").join(&replacement).is_dir(),
                "{row} / third forced replace: the newly replaced deck's sources stay for its backup"
            );
        }
    }
}

#[test]
fn generate_print_normalizes_exactly_one_trailing_newline() {
    for reply in [
        "## Generated Q\nGenerated A",
        "## Generated Q\nGenerated A\n",
    ] {
        let dir = TempDir::new().unwrap();
        let cli = fake_claude(dir.path(), reply);
        let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
        let out = alix_for_with_settings(
            dir.path(),
            &settings,
            &["deck", "generate", "https://example.org/page", "--print"],
        );

        assert!(out.status.success(), "stderr: {}", stderr(&out));
        assert_eq!("## Generated Q\nGenerated A\n", stdout(&out));
    }
}

#[test]
fn generate_over_an_existing_deck_replaces_it_instead_of_writing_a_new_one() {
    let dir = TempDir::new().unwrap();
    let cli = fake_claude(dir.path(), "## Generated Q\nGenerated A\n");
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let args = |extra: &[&str]| {
        let mut a = vec![
            "deck".to_string(),
            "generate".to_string(),
            "https://example.org/page".to_string(),
            "--into".to_string(),
            ws.to_str().unwrap().to_string(),
            "--output".to_string(),
            "gen".to_string(),
        ];
        a.extend(extra.iter().map(|s| s.to_string()));
        a
    };

    let first = alix_for_with_settings(
        &ws,
        &settings,
        &args(&[]).iter().map(String::as_str).collect::<Vec<_>>(),
    );
    assert!(first.status.success(), "stderr: {}", stderr(&first));
    assert!(stdout(&first).contains("Wrote"), "{}", stdout(&first));

    // The destination now exists, so the second run takes the replace path:
    // it rewrites the deck in place and reports wiped progress, rather than
    // placing a fresh one.
    let second = alix_for_with_settings(
        &ws,
        &settings,
        &args(&["--force"])
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
    );
    assert!(second.status.success(), "stderr: {}", stderr(&second));
    assert!(
        stdout(&second).contains("Replaced"),
        "an existing destination must be replaced, not written anew: {}",
        stdout(&second)
    );
    assert!(ws.join("decks/gen.md").is_file());
}

#[test]
fn generate_forwards_structured_agent_progress_without_printing_partial_markdown() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new().unwrap();
    let cli = dir.path().join("fake-claude");
    std::fs::write(
        &cli,
        r###"#!/bin/sh
cat >/dev/null
printf '%s\n' '{"type":"system","subtype":"init"}'
printf '%s\n' '{"type":"assistant","message":{"content":[{"type":"tool_use","name":"WebFetch","input":{"url":"https://example.org"}}]}}'
printf '%s\n' '{"type":"assistant","message":{"content":[{"type":"text","text":"partial deck must stay hidden"}]}}'
printf '%s\n' '{"type":"result","subtype":"success","result":"## Generated Q\nGenerated A\n"}'
"###,
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let settings = format!("[ask]\ncommand = \"{}\"\n", cli.display());
    let out = alix_for_with_settings(
        dir.path(),
        &settings,
        &["deck", "generate", "https://example.org/page", "--print"],
    );

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stderr(&out).contains("Claude: fetching the source..."),
        "stderr: {}",
        stderr(&out)
    );
    assert!(!stderr(&out).contains("partial deck must stay hidden"));
    assert!(stdout(&out).contains("## Generated Q\nGenerated A"));
}

#[test]
fn generate_single_deck_passes_goal_language_and_card_style_to_the_model() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new().unwrap();
    let prompt = dir.path().join("prompt.txt");
    let reply = dir.path().join("reply.txt");
    std::fs::write(
        &reply,
        "---\nchoices: single\n---\n## Welche Stadt ist die Hauptstadt?\n- [ ] Hamburg\n- [x] Berlin\n- [ ] München\n",
    )
    .unwrap();
    let cli = dir.path().join("fake-claude");
    std::fs::write(
        &cli,
        format!(
            "#!/bin/sh\ncat > {}\ncat {}\n",
            prompt.display(),
            reply.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let settings = format!(
        "[ask]\ncommand = \"{}\"\ntimeout_secs = 10\n",
        cli.display()
    );
    let out = alix_for_with_settings(
        dir.path(),
        &settings,
        &[
            "deck",
            "generate",
            "https://example.org/page",
            "--goal",
            "recognize Germany's institutions",
            "--language",
            "German",
            "--audience",
            "new voters",
            "--card-style",
            "authored-choices",
            "--print",
        ],
    );

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let prompt = std::fs::read_to_string(prompt).unwrap();
    assert!(prompt.contains("recognize Germany's institutions"));
    assert!(prompt.contains("German"));
    assert!(prompt.contains("new voters"));
    assert!(prompt.contains("authored multiple-choice"));
}

#[test]
fn generate_workspace_applies_goal_language_audience_and_card_style() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new().unwrap();
    let source = dir.path().join("source");
    std::fs::create_dir(&source).unwrap();
    write(&source, "notes.md", "Berlin is Germany's capital.\n");

    let plan = write(
        dir.path(),
        "plan.txt",
        "Goal    recognize institutions\n\
         Source  notes\n\
         Spine   basics\n\n\
         1. [deck] Institutions\n\
            requires: none\n\
         2. [deck] Terms\n\
            requires: 1\n",
    );
    let filled = write(
        dir.path(),
        "filled.txt",
        "=== item 1 ===\n\
         ## Welche Stadt ist die Hauptstadt?\n\
         - [ ] Hamburg\n\
         - [x] Berlin\n\
         - [ ] München\n\
         > [!NOTE]\n\
         > Hamburg und München sind Großstädte, aber keine Bundeshauptstadt.\n\
         <!-- at: src:notes.md:1 -->\n\
         === sources ===\n\
         [{\"path\": \"notes.md\"}]\n\
         === item 2 ===\n\
         ## Welche Ebene ist hier gemeint?\n\
         - [ ] Kommune\n\
         - [x] Bund\n\
         - [ ] Land\n\
         > [!NOTE]\n\
         > Kommune und Land bezeichnen andere staatliche Ebenen.\n\
         <!-- at: src:notes.md:1 -->\n\
         === sources ===\n\
         [{\"path\": \"notes.md\"}]\n",
    );
    let request = dir.path().join("request.txt");
    let cli = dir.path().join("fake-claude");
    std::fs::write(
        &cli,
        format!(
            "#!/bin/sh\ncat > {request}\n\
             if grep -q 'Now WRITE THE FULL CONTENT' {request}; then\n\
               cat {filled}\n\
             else\n\
               cat {plan}\n\
             fi\n",
            request = request.display(),
            filled = filled,
            plan = plan,
        ),
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let settings = format!(
        "[ask]\ncommand = \"{}\"\ntimeout_secs = 10\n",
        cli.display()
    );
    let icon = write(
        dir.path(),
        "icon.svg",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\"></svg>\n",
    );
    let workspace = dir.path().join("workspace");
    std::fs::create_dir(&workspace).unwrap();

    let out = alix_for_with_settings(
        dir.path(),
        &settings,
        &[
            "workspace",
            "generate",
            source.to_str().unwrap(),
            "--into",
            workspace.to_str().unwrap(),
            "--icon",
            &icon,
            "--goal",
            "recognize Germany's institutions",
            "--language",
            "German",
            "--audience",
            "new voters",
            "--card-style",
            "authored-choices",
            "--yes",
        ],
    );

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stderr(&out).contains("Claude: producing a response..."),
        "workspace generation should report wrapper activity: {}",
        stderr(&out)
    );
    assert!(
        stdout(&out).contains("2 filled, 0 stub(s) (0 traces, 2 decks)."),
        "stdout: {}",
        stdout(&out)
    );
    assert!(
        stdout(&out).contains("source and image asset(s) for 2 deck(s)"),
        "stdout: {}",
        stdout(&out)
    );
    let request = std::fs::read_to_string(request).unwrap();
    assert!(request.contains("recognize Germany's institutions"));
    assert!(request.contains("German"));
    assert!(request.contains("new voters"));
    assert!(request.contains("authored multiple-choice"));
    assert!(
        request.contains("<!-- at: src:file:start-end -->"),
        "the fill prompt teaches the keyed locator: {request}"
    );
    let manifest = std::fs::read_to_string(workspace.join("alix.toml")).unwrap();
    let source_root = source.canonicalize().unwrap();
    assert!(
        manifest.contains(&format!("[cite]\nsrc = \"{}\"\n", source_root.display())),
        "the manifest declares the input root under `src`: {manifest}"
    );
    for name in ["01-institutions.md", "02-terms.md"] {
        let deck = alix::deck::Deck::load(workspace.join("decks").join(name)).unwrap();
        assert!(
            deck.cards
                .iter()
                .all(|card| card.authored_distractors.len() == 2),
            "{name} should contain only authored three-option cards"
        );
    }
}

#[test]
fn generated_workspace_reports_one_stub_and_stays_silent_at_zero_frozen_assets() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new().unwrap();
    let source = dir.path().join("source");
    std::fs::create_dir(&source).unwrap();
    write(&source, "notes.md", "local exploration seed\n");
    let plan = write(
        dir.path(),
        "plan.txt",
        "Goal    learn two topics\n\
         Source  public material\n\
         Spine   first to second\n\n\
         1. [deck] First\n\
            requires: none\n\
         2. [deck] Second\n\
            requires: 1\n",
    );
    let filled = write(
        dir.path(),
        "filled.txt",
        "=== item 1 ===\n## First question\nFirst answer\n=== sources ===\n[{\"path\": \"notes.md\"}]\n",
    );
    let request = dir.path().join("request.txt");
    let cli = dir.path().join("fake-claude");
    std::fs::write(
        &cli,
        format!(
            "#!/bin/sh\ncat > \"{request}\"\n\
             if grep -q 'Now WRITE THE FULL CONTENT' \"{request}\"; then \
             cat \"{filled}\"; else cat \"{plan}\"; fi\n",
            request = request.display(),
            filled = filled,
            plan = plan,
        ),
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let settings = format!(
        "[ask]\ncommand = \"{}\"\ntimeout_secs = 10\n",
        cli.display()
    );
    let icon = write(
        dir.path(),
        "icon.svg",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\"></svg>\n",
    );
    let workspace = dir.path().join("workspace");

    let out = alix_for_with_settings(
        dir.path(),
        &settings,
        &[
            "workspace",
            "generate",
            source.to_str().unwrap(),
            "--into",
            workspace.to_str().unwrap(),
            "--icon",
            &icon,
            "--yes",
        ],
    );

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("1 filled, 1 stub(s) (0 traces, 2 decks)."),
        "stdout: {}",
        stdout(&out)
    );
    assert!(
        !stdout(&out).contains("asset(s)"),
        "zero frozen assets must not print a summary: {}",
        stdout(&out)
    );
    assert!(
        stdout(&out).contains("Froze 1 source file(s) for the exam."),
        "the filled deck's listed file is frozen: {}",
        stdout(&out)
    );
}

#[test]
fn two_link_flags_write_two_link_entries() {
    let dir = TempDir::new().unwrap();
    let cli = fake_claude(
        dir.path(),
        "---\nlink: https://mirror.example/page\n---\n\n## Generated Q\nGenerated A\n",
    );
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "").unwrap();

    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        &ws,
        &settings,
        &[
            "deck",
            "generate",
            "https://mirror.example/page",
            "--link",
            "https://a.example/page",
            "--link",
            "https://b.example/page",
            "--into",
            ws.to_str().unwrap(),
            "--output",
            "gen",
        ],
    );

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let deck = std::fs::read_to_string(ws.join("decks/gen.md")).unwrap();
    assert!(
        deck.contains(
            "link:\n  - \"https://mirror.example/page\"\n  - \"https://a.example/page\"\n  - \"https://b.example/page\"\n"
        ),
        "{deck}"
    );
    assert_eq!(
        vec![
            "https://mirror.example/page",
            "https://a.example/page",
            "https://b.example/page"
        ],
        alix::deck::Deck::load(ws.join("decks/gen.md"))
            .unwrap()
            .links
    );
}

#[test]
fn generate_single_deck_print_flag_prints_without_writing() {
    let dir = TempDir::new().unwrap();
    let cli = fake_claude(dir.path(), "## Generated Q\nGenerated A\n");
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        dir.path(),
        &settings,
        &["deck", "generate", "https://example.org/page", "--print"],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(stdout(&out).contains("Generated Q"), "{}", stdout(&out));
    assert!(
        stderr(&out).contains("cards, not written; --print"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn generate_single_deck_refuses_to_clobber_without_force_then_force_overwrites() {
    let dir = TempDir::new().unwrap();
    let cli = fake_claude(dir.path(), "## Generated Q\nGenerated A\n");
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let args = [
        "deck",
        "generate",
        "https://example.org/page",
        "--into",
        ws.to_str().unwrap(),
        "--output",
        "gen",
    ];
    let first = alix_for_with_settings(&ws, &settings, &args);
    assert!(first.status.success(), "stderr: {}", stderr(&first));

    let second = alix_for_with_settings(&ws, &settings, &args);
    assert!(!second.status.success());
    assert!(
        stderr(&second).contains("already exists; pass --force to overwrite"),
        "stderr: {}",
        stderr(&second)
    );

    let mut forced = args.to_vec();
    forced.push("--force");
    let third = alix_for_with_settings(&ws, &settings, &forced);
    assert!(third.status.success(), "stderr: {}", stderr(&third));
}

#[test]
fn generate_single_deck_rejects_invalid_math_without_touching_the_destination() {
    let dir = TempDir::new().unwrap();
    let cli = fake_claude(dir.path(), "## Generated Q\n$\\frac{1$\n");
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    let target = write(&ws.join("decks"), "gen.md", "original bytes\n");
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        &ws,
        &settings,
        &[
            "deck",
            "generate",
            "https://example.org/page",
            "--into",
            ws.to_str().unwrap(),
            "--output",
            "gen",
            "--force",
        ],
    );

    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("invalid LaTeX math"),
        "stderr: {}",
        stderr(&out)
    );
    assert_eq!("original bytes\n", std::fs::read_to_string(target).unwrap());
    assert_eq!(1, std::fs::read_dir(ws.join("decks")).unwrap().count());
}

#[test]
fn generate_single_deck_invalid_math_creates_no_new_destination() {
    let dir = TempDir::new().unwrap();
    let cli = fake_claude(dir.path(), "## Generated Q\n$\\frac{1$\n");
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        &ws,
        &settings,
        &[
            "deck",
            "generate",
            "https://example.org/page",
            "--into",
            ws.to_str().unwrap(),
            "--output",
            "gen",
        ],
    );

    assert!(!out.status.success());
    assert!(!ws.join("decks/gen.md").exists());
}

#[test]
fn generate_single_deck_prints_invalid_math_with_a_warning_without_writing() {
    let dir = TempDir::new().unwrap();
    let cli = fake_claude(dir.path(), "## Generated Q\n$\\frac{1$\n");
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        dir.path(),
        &settings,
        &["deck", "generate", "https://example.org/page", "--print"],
    );

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(stdout(&out).contains("$\\frac{1$"));
    assert!(
        stderr(&out).contains("invalid LaTeX math"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn generate_single_deck_still_saves_text_that_does_not_parse() {
    let dir = TempDir::new().unwrap();
    let cli = fake_claude(dir.path(), "## missing answer\n");
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        &ws,
        &settings,
        &[
            "deck",
            "generate",
            "https://example.org/page",
            "--into",
            ws.to_str().unwrap(),
            "--output",
            "draft",
        ],
    );

    assert!(!out.status.success());
    assert!(ws.join("decks/draft.md").exists());
    assert!(
        stderr(&out).contains("Saved the generated deck"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn generate_deck_takes_a_directory_whole_and_never_explores_it() {
    let dir = TempDir::new().unwrap();
    let src = dir.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    write(&src, "notes.md", "some source material\n");
    let cli = fake_claude(dir.path(), "## Q\nA\n");
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        dir.path(),
        &settings,
        &["deck", "generate", src.to_str().unwrap(), "--print"],
    );

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        !stderr(&out).contains("Exploring"),
        "asking for a deck must not spend an exploration pass: {}",
        stderr(&out)
    );
    assert!(
        stderr(&out).contains("Generating a deck from"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn generate_workspace_refuses_a_source_that_is_not_a_directory() {
    let dir = TempDir::new().unwrap();
    let out = alix_for_with_settings(
        dir.path(),
        "[ask]\ncommand = \"/nonexistent/claude-xyz\"\ntimeout_secs = 5\n",
        &["workspace", "generate", "https://example.org/page"],
    );

    assert!(!out.status.success(), "stdout: {}", stdout(&out));
    let err = stderr(&out);
    assert!(
        err.contains("built from a directory") && err.contains("alix deck generate"),
        "the refusal names the command that fits the source: {err}"
    );
}

#[test]
fn generate_workspace_with_a_one_item_plan_still_builds_a_workspace() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new().unwrap();
    let src = dir.path().join("src");
    std::fs::create_dir(&src).unwrap();
    write(&src, "notes.md", "some source material\n");
    let request = dir.path().join("request.txt");
    let plan = write(
        dir.path(),
        "plan.txt",
        "1. [deck] The facts\n   requires: none\n",
    );
    let deck = write(dir.path(), "generated.txt", "## Generated Q\nGenerated A\n");
    let cli = dir.path().join("fake-claude");
    std::fs::write(
        &cli,
        format!(
            "#!/bin/sh\ncat > {request}\n\
             if grep -q 'Output a PLAN' {request}; then\n\
               cat {plan}\n\
             else\n\
               cat {deck}\n\
             fi\n",
            request = request.display(),
            plan = plan,
            deck = deck,
        ),
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let ws = dir.path().join("ws");
    let settings = format!(
        "[ask]\ncommand = \"{}\"\ntimeout_secs = 10\n",
        cli.display()
    );
    let out = alix_for_with_settings(
        dir.path(),
        &settings,
        &[
            "workspace",
            "generate",
            src.to_str().unwrap(),
            "--into",
            ws.to_str().unwrap(),
            "--yes",
        ],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("Open it:  alix profile main"),
        "a generated workspace names its owning profile: {}",
        stdout(&out)
    );
    assert!(
        !stdout(&out).contains("Open it:  alix /"),
        "a generated workspace must not print the removed path launch form: {}",
        stdout(&out)
    );
    assert!(
        stderr(&out).contains("Exploring"),
        "stderr: {}",
        stderr(&out)
    );
    assert!(
        ws.join("alix.toml").is_file(),
        "the destination is a workspace, not a bare deck"
    );
    let members: Vec<_> = std::fs::read_dir(ws.join("decks"))
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".md"))
        .collect();
    assert_eq!(
        1,
        members.len(),
        "a one-item plan builds a workspace holding that one deck: {members:?}"
    );
}

// ── `alix deck augment`: each target, fake backend ──────────────────────────

#[test]
fn augment_choices_caches_distractors_for_two_cards() {
    let dir = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "quiz.md",
        "---\nformat-version: 1\nid: \"deck-quiz\"\n---\n## Q1\nA1\n<!-- id: card-q1 -->\n\n## Q2\nA2\n<!-- id: card-q2 -->\n",
    );
    let cli = fake_claude(dir.path(), r#"{"0": ["W1", "W2"], "1": ["W3", "W4"]}"#);
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        dir.path(),
        &settings,
        &["deck", "augment", &deck, "--target", "choices"],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("augmented 2 of 2 cards"),
        "{}",
        stdout(&out)
    );
    let cached = augmentation_text(&deck);
    assert!(cached.contains("W1"), "{cached}");
    assert!(cached.contains("W3"), "{cached}");
    assert!(
        !dir.path().join(".alix/augment").exists(),
        "machine state must not relocate shareable augmentation"
    );
}

#[test]
fn deck_progress_commands_do_not_offer_a_store_override() {
    for (name, args) in [
        ("stats", &["stats", "--help"][..]),
        ("list", &["list", "--help"][..]),
        ("reset", &["reset", "--help"][..]),
        ("deck-augment", &["deck", "augment", "--help"][..]),
        ("workspace-augment", &["workspace", "augment", "--help"][..]),
        ("deck-remove", &["deck", "remove", "--help"][..]),
        ("deck-restore", &["deck", "restore", "--help"][..]),
    ] {
        let out = alix(args);
        assert!(out.status.success(), "{name}: stderr: {}", stderr(&out));
        assert!(
            !stdout(&out).contains("--store"),
            "{name}: progress is colocated, so its help must not offer --store: {}",
            stdout(&out)
        );
    }
}

#[test]
fn workspace_augmentation_stays_in_the_content_root() {
    let dir = TempDir::new().unwrap();
    let workspace = dir.path().join("workspace");
    std::fs::create_dir_all(workspace.join("decks")).unwrap();
    std::fs::write(workspace.join("alix.toml"), "title = \"Quiz\"\n").unwrap();
    let deck = write(
        &workspace.join("decks"),
        "quiz.md",
        "---\nformat-version: 1\nid: \"deck-quiz\"\n---\n## Q1\nA1\n<!-- id: card-q1 -->\n",
    );
    let cli = fake_claude(dir.path(), r#"{"0": ["W1", "W2"]}"#);
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        &workspace,
        &settings,
        &["deck", "augment", &deck, "--target", "choices"],
    );

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(workspace.join("augment/deck-quiz.json").is_file());
    assert!(!workspace.join(".alix/augment").exists());
}

#[test]
fn workspace_augment_batches_every_member_deck_into_one_call() {
    let dir = TempDir::new().unwrap();
    let workspace = dir.path().join("workspace");
    std::fs::create_dir_all(workspace.join("decks")).unwrap();
    std::fs::write(workspace.join("alix.toml"), "title = \"Quiz\"\n").unwrap();
    write(
        &workspace.join("decks"),
        "one.md",
        "---\nformat-version: 1\nid: \"deck-one\"\n---\n## Q1\nA1\n<!-- id: card-q1 -->\n",
    );
    write(
        &workspace.join("decks"),
        "two.md",
        "---\nformat-version: 1\nid: \"deck-two\"\n---\n## Q2\nA2\n<!-- id: card-q2 -->\n",
    );
    let cli = fake_claude(dir.path(), r#"{"0": ["W1", "W2"], "1": ["W3", "W4"]}"#);
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        &workspace,
        &settings,
        &[
            "workspace",
            "augment",
            workspace.to_str().unwrap(),
            "--target",
            "choices",
        ],
    );

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stderr(&out).contains("Generating multiple-choice distractors for \"Quiz\""),
        "the batched call is announced with its target and the workspace title: {}",
        stderr(&out)
    );
    assert!(
        stdout(&out).contains("augmented 2 of 2 cards"),
        "both decks' cards must ride one batched call, not one call per deck: {}",
        stdout(&out)
    );

    let one = std::fs::read_to_string(workspace.join("augment/deck-one.json")).unwrap();
    let two = std::fs::read_to_string(workspace.join("augment/deck-two.json")).unwrap();
    assert!(
        one.contains("W1") && !one.contains("W3"),
        "each card's distractors must land in its OWN deck's document: {one}"
    );
    assert!(
        two.contains("W3") && !two.contains("W1"),
        "and not spill into a sibling's: {two}"
    );
}

#[test]
fn workspace_augment_refuses_an_unparseable_manifest_before_writing() {
    let dir = TempDir::new().unwrap();
    let workspace = dir.path().join("workspace");
    std::fs::create_dir_all(workspace.join("decks")).unwrap();
    std::fs::write(workspace.join("alix.toml"), "title = [unterminated\n").unwrap();
    write(
        &workspace.join("decks"),
        "one.md",
        "---\nformat-version: 1\nid: \"deck-one\"\n---\n## Q1\nA1\n<!-- id: card-q1 -->\n",
    );
    let cli = fake_claude(dir.path(), r#"{"0": ["W1", "W2"]}"#);
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        &workspace,
        &settings,
        &[
            "workspace",
            "augment",
            workspace.to_str().unwrap(),
            "--target",
            "choices",
        ],
    );

    assert!(
        !out.status.success(),
        "an unreadable manifest must stop the mutating command: stdout: {} stderr: {}",
        stdout(&out),
        stderr(&out)
    );
    assert!(
        !workspace.join("augment").exists(),
        "the refusal must happen before augmentation is persisted"
    );
}

#[test]
fn workspace_augment_format_reshapes_a_member_decks_card() {
    let dir = TempDir::new().unwrap();
    let workspace = dir.path().join("workspace");
    std::fs::create_dir_all(workspace.join("decks")).unwrap();
    std::fs::write(workspace.join("alix.toml"), "title = \"Parts\"\n").unwrap();
    std::fs::write(
        workspace.join("decks/parts.md"),
        "---\nformat-version: 1\nid: \"deck-parts\"\n---\n## List the parts\nA, B, C\n<!-- id: card-parts1 -->\n",
    )
    .unwrap();
    let cli = fake_claude(
        dir.path(),
        r#"{"0": {"back": ["A", "B", "C"], "mode": "line"}}"#,
    );
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        &workspace,
        &settings,
        &[
            "workspace",
            "augment",
            workspace.to_str().unwrap(),
            "--target",
            "format",
        ],
    );

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let cached = std::fs::read_to_string(workspace.join("augment/deck-parts.json")).unwrap();
    assert!(
        cached.contains("LineByLine"),
        "the member card's reshape is cached in its deck's document: {cached}"
    );
}

#[test]
fn workspace_augment_does_not_offer_a_review_order() {
    let dir = TempDir::new().unwrap();
    let workspace = dir.path().join("workspace");
    std::fs::create_dir_all(workspace.join("decks")).unwrap();
    std::fs::write(workspace.join("alix.toml"), "title = \"Quiz\"\n").unwrap();

    let out = alix(&[
        "workspace",
        "augment",
        workspace.to_str().unwrap(),
        "--target",
        "order",
    ]);

    assert!(
        !out.status.success(),
        "a review order is built per deck, so the workspace command must not accept it"
    );
    assert!(
        stderr(&out).contains("invalid value"),
        "clap must reject it at parse time rather than the command failing later: {}",
        stderr(&out)
    );
}

#[test]
fn workspace_augment_refuses_a_plain_folder() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("decks");
    std::fs::create_dir_all(&folder).unwrap();

    let out = alix_for(
        dir.path(),
        &[
            "workspace",
            "augment",
            folder.to_str().unwrap(),
            "--target",
            "choices",
        ],
    );

    assert!(!out.status.success(), "stdout: {}", stdout(&out));
    assert!(
        stderr(&out).contains("is not a workspace"),
        "the refusal must name what is wrong: {}",
        stderr(&out)
    );
}

#[test]
fn augment_notes_caches_a_trivia_note() {
    let dir = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "quiz.md",
        "---\nformat-version: 1\nid: \"deck-quiz\"\n---\n## Q1\nA1\n<!-- id: card-q1 -->\n",
    );
    let cli = fake_claude(dir.path(), r#"{"0": "a fun fact"}"#);
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        dir.path(),
        &settings,
        &["deck", "augment", &deck, "--target", "notes"],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let cached = augmentation_text(&deck);
    assert!(cached.contains("a fun fact"), "{cached}");
}

#[test]
fn augment_caches_beside_the_loose_deck() {
    let decks = tempfile::tempdir().unwrap();
    let deck = write(
        decks.path(),
        "quiz.md",
        "---\nformat-version: 1\nid: \"deck-quiz\"\n---\n## Q1\nA1\n<!-- id: card-q1 -->\n",
    );
    let cli = fake_claude(decks.path(), r#"{"0": "a fun fact"}"#);

    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        decks.path(),
        &settings,
        &["deck", "augment", &deck, "--target", "notes"],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));

    let cached = augmentation_text(&deck);
    assert!(cached.contains("a fun fact"), "{cached}");
}

#[test]
fn augment_questions_caches_a_reworded_variant() {
    let dir = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "quiz.md",
        "---\nformat-version: 1\nid: \"deck-quiz\"\n---\n## Q1\nA1\n<!-- id: card-q1 -->\n",
    );
    let cli = fake_claude(dir.path(), r#"{"0": ["Rephrased Q1?"]}"#);
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        dir.path(),
        &settings,
        &["deck", "augment", &deck, "--target", "questions"],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let cached = augmentation_text(&deck);
    assert!(cached.contains("Rephrased Q1?"), "{cached}");
}

#[test]
fn augment_questions_on_a_cloze_only_deck_errors() {
    let dir = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "c.md",
        "---\nformat-version: 1\nid: \"deck-cloze\"\n---\n## Complete\nThe capital of France is Paris.\n<!-- blank: span hidden=\"Paris\" b:a1b2c3 -->\n<!-- id: card-c1 -->\n",
    );
    let out = alix_for_with_settings(
        dir.path(),
        "[ask]\ncommand = \"/nonexistent/x\"\n",
        &["deck", "augment", &deck, "--target", "questions"],
    );
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("no plain (non-cloze) cards to add question variants to"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn augment_keypoints_caches_decomposed_claims() {
    let dir = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "quiz.md",
        "---\nformat-version: 1\nid: \"deck-quiz\"\n---\n## Q1\nA1\n<!-- id: card-q1 -->\n",
    );
    let cli = fake_claude(dir.path(), r#"{"0": ["point one", "point two"]}"#);
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        dir.path(),
        &settings,
        &["deck", "augment", &deck, "--target", "keypoints"],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let cached = augmentation_text(&deck);
    assert!(cached.contains("point one"), "{cached}");
    assert!(cached.contains("point two"), "{cached}");
}

#[test]
fn augment_order_prints_and_caches_the_walk() {
    let dir = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "quiz.md",
        "---\nformat-version: 1\nid: \"deck-quiz\"\n---\n## Q1\nA1\n<!-- id: card-q1 -->\n\n## Q2\nA2\n<!-- id: card-q2 -->\n",
    );
    let cli = fake_claude(
        dir.path(),
        r#"{"principle": "by difficulty", "edges": [{"from": 0, "to": 1, "label": "builds on"}], "walk": [0, 1], "regions": []}"#,
    );
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        dir.path(),
        &settings,
        &["deck", "augment", &deck, "--target", "order"],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("order 'pedagogical order'"), "{text}");
    assert!(text.contains("by difficulty"), "{text}");
    assert!(text.contains("(1 order stored for this deck)"), "{text}");
}

#[test]
fn augment_on_an_empty_deck_errors_without_calling_the_backend() {
    let dir = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "empty.md",
        "---\nformat-version: 1\nid: deck-emptydeck\n---\n# Nothing\n",
    );
    let out = alix_for_with_settings(
        dir.path(),
        "[ask]\ncommand = \"/nonexistent/x\"\n",
        &["deck", "augment", &deck, "--target", "choices"],
    );
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("there are no cards to augment"),
        "stderr: {}",
        stderr(&out)
    );
}

// ── `alix deck import` ───────────────────────────────────────────────────────

#[test]
fn deck_init_stamps_an_intended_markdown_deck() {
    let dir = TempDir::new().unwrap();
    let deck = write(dir.path(), "notes.md", "## Question\nAnswer\n");

    let out = alix_for(dir.path(), &["deck", "init", &deck]);

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("Initialized"),
        "stdout: {}",
        stdout(&out)
    );
    let stamped = std::fs::read_to_string(&deck).unwrap();
    assert!(stamped.starts_with("---\nid: \"deck-"), "{stamped}");
    assert_eq!(1, stamped.matches("<!-- id: ").count(), "{stamped}");
}

#[test]
fn deck_init_keeps_a_display_table_span_above_the_card_id() {
    let dir = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "capitals.md",
        "## Capitals\n| Country | Capital |\n| --- | --- |\n| France | Paris |\n| Italy | Rome |\n<!-- blank: span hidden=\"Paris\" b:a1b2c3 -->\n",
    );

    let out = alix_for(dir.path(), &["deck", "init", &deck]);

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let stamped = std::fs::read_to_string(&deck).unwrap();
    let span = stamped.find("<!-- blank: span").unwrap();
    let card_id = stamped.find("<!-- id: card-").unwrap();
    assert!(
        span < card_id,
        "the span directive must precede the card id: {stamped}"
    );
}

#[test]
fn deck_init_refuses_plain_prose_without_changing_it() {
    let dir = TempDir::new().unwrap();
    let original = "# Notes\n\nordinary prose\n";
    let path = write(dir.path(), "notes.md", original);

    let out = alix_for(dir.path(), &["deck", "init", &path]);

    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("is not a deck"),
        "stderr: {}",
        stderr(&out)
    );
    assert_eq!(original, std::fs::read_to_string(path).unwrap());
}

/// One law over every command that resolves a workspace from a deck path. A
/// new such command joins the list; it does not get its own test.
#[test]
fn a_relative_deck_path_resolves_the_same_workspace_as_an_absolute_one() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    let decks = ws.join("decks");
    std::fs::create_dir(&decks).unwrap();
    let deck = write(
        &decks,
        "d.md",
        "---\nformat-version: 1\nid: deck-relativerelativerelativ\n---\n\
         ## Q1\nA1\n<!-- id: card-relone -->\n",
    );

    let mut store = alix::state::open_store(Path::new(&deck), ws).unwrap();
    let state = store.get_or_insert("card-relone");
    state.total_reviews = 7;
    state.total_passes = 5;
    store.save().unwrap();

    let home = TempDir::new().unwrap();

    for command in ["stats", "list"] {
        let absolute = alix_env(&[command, &deck], home.path(), &[]);
        let relative = alix_in(&decks, home.path(), &[command, "d.md"]);
        assert_eq!(
            absolute.status.code(),
            relative.status.code(),
            "`alix {command} d.md` exited differently: {} / {}",
            stderr(&absolute),
            stderr(&relative)
        );
        assert_eq!(
            String::from_utf8_lossy(&absolute.stdout),
            String::from_utf8_lossy(&relative.stdout),
            "`alix {command} d.md` from inside decks/ must match the absolute spelling"
        );
    }
}

/// The same law for a folder argument. It is a separate test because `doctor`
/// echoes the path it was handed, so only the resolved lines can be compared.
#[test]
fn a_relative_profile_root_resolves_the_same_store_as_an_absolute_one() {
    let temp_root = TempDir::new().unwrap();
    let poisoned_root = temp_root.path().join("store-in-path");
    std::fs::create_dir(&poisoned_root).unwrap();
    let dir = TempDir::new_in(&poisoned_root).unwrap();
    // Canonical, because a process started in `ws` reports its resolved cwd:
    // macOS symlinks its temp dir, so the two spellings would print different
    // paths for the same store.
    let ws = &dir.path().canonicalize().unwrap();
    let ws = ws.as_path();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    let decks = ws.join("decks");
    std::fs::create_dir(&decks).unwrap();
    write(
        &decks,
        "d.md",
        "---
format-version: 1
id: deck-relativerelativerelativ
---
         ## Q1 <!-- id: card-relone -->
A1
",
    );
    let home = TempDir::new_in(&poisoned_root).unwrap();
    add_profile_owning(home.path(), "main", ws);

    let store_line = |out: &Output| {
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .find(|line| {
                let mut columns = line.split_whitespace();
                matches!(columns.next(), Some("✓" | "!" | "✗")) && columns.next() == Some("store")
            })
            .unwrap_or_default()
            .to_string()
    };
    let absolute = alix_env(&["doctor", &decks.to_string_lossy()], home.path(), &[]);
    let relative = alix_in(ws, home.path(), &["doctor", "decks"]);

    assert!(
        store_line(&absolute).contains(&*ws.to_string_lossy()),
        "the absolute spelling names the workspace store: {}",
        store_line(&absolute)
    );
    assert_eq!(
        store_line(&absolute),
        store_line(&relative),
        "`alix doctor decks` from the workspace root must resolve the same store"
    );
}

#[test]
fn deck_init_freezes_its_excerpts_when_named_by_a_relative_path() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    let decks = ws.join("decks");
    std::fs::create_dir(&decks).unwrap();
    std::fs::write(decks.join("notes.md"), "the cited paragraph\nsecond line\n").unwrap();
    std::fs::write(
        decks.join("d.md"),
        format!(
            "---\ncite:\n  - src: {0}\n---\n\n## what does it say\nthe cited paragraph\n\
             <!-- at: src:notes.md:1-2 -->\n",
            decks.display()
        ),
    )
    .unwrap();

    // The obvious way to do it: from inside the folder, by bare file name.
    let home = TempDir::new().unwrap();
    add_profile_owning(home.path(), "main", ws);
    let out = alix_in(&decks, home.path(), &["deck", "init", "d.md"]);

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let text = std::fs::read_to_string(decks.join("d.md")).unwrap();
    assert!(
        text.contains("fingerprint: ") && text.contains("asset: asset-"),
        "a relative path must freeze the excerpt exactly as an absolute one does: {text}"
    );
}

/// The two findings that quote the frontmatter key back at the reader. They
/// are what make the single spelling in `parser::PERSONAL_PARENT_KEY` fail
/// loudly: a message naming a key the parser rejects sends the reader to edit
/// a working file into a broken one.
#[test]
fn doctor_quotes_the_personal_key_the_parser_actually_accepts() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    let decks = ws.join("decks");
    std::fs::create_dir(&decks).unwrap();
    write(
        &decks,
        "spanish.md",
        "---\nformat-version: 1\nid: deck-spanishspanishspanishspa\n---\n\
         ## darse cuenta\nto realise\n<!-- id: card-onetwothreefourfivesixsev -->\n",
    );
    write(
        &decks,
        "german.md",
        "---\nformat-version: 1\nid: deck-germangermangermangerm\n---\n\
         ## sich freuen\nto be glad\n<!-- id: card-sevensixfivefourthreetwoone -->\n",
    );
    // Names a deck that exists, but not the one it sits beside.
    write(
        &decks,
        "spanish.local.md",
        "---\nformat-version: 1\nfor: deck-germangermangermangerm\n---\n\n\
         <!-- note: card-onetwothreefourfivesixsev -->\n> [!NOTE]\n> mine\n",
    );
    // Carries the key without the name that would make it a personal file.
    write(
        &decks,
        "notes.md",
        "---\nfor: deck-spanishspanishspanishspa\n---\n\nordinary prose\n",
    );

    let err = stderr(&alix_for(dir.path(), &["doctor", ws.to_str().unwrap()]));

    assert!(
        err.contains(
            "spanish.local.md: `for: deck-germangermangermangerm` but the deck it sits beside is deck-spanishspanishspanishspa"
        ),
        "the mismatch quotes the key, the named deck and the neighbour: {err}"
    );
    assert!(
        err.contains("notes.md: carries `for:` but is not named `<deck>.local.md`"),
        "the suffix finding quotes the key: {err}"
    );
}

#[test]
fn deck_init_refuses_a_personal_file_without_changing_it() {
    let dir = TempDir::new().unwrap();
    write(dir.path(), "spanish.md", "## darse cuenta\nto realise\n");
    let original = "---\nformat-version: 1\nfor: deck-spanishspanishspanishspa\n---\n\n\
                    <!-- note: card-onetwothreefourfivesixsev -->\n> [!NOTE]\n> mine\n";
    let path = write(dir.path(), "spanish.local.md", original);

    let out = alix_for(dir.path(), &["deck", "init", &path]);

    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("is a personal file, not a deck"),
        "stderr: {}",
        stderr(&out)
    );
    assert_eq!(
        original,
        std::fs::read_to_string(path).unwrap(),
        "the refusal must not stamp it with an `id:` of its own"
    );
}

#[test]
fn deck_init_refuses_a_generic_frontmatter_id_without_changing_it() {
    let dir = TempDir::new().unwrap();
    let original = "---\nid: \"article\"\n---\n## Question\nAnswer\n";
    let path = write(dir.path(), "notes.md", original);

    let out = alix_for(dir.path(), &["deck", "init", &path]);

    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("`deck-<token>` id"),
        "stderr: {}",
        stderr(&out)
    );
    assert_eq!(original, std::fs::read_to_string(path).unwrap());
}

#[test]
fn doctor_recommends_initializing_deck_like_markdown() {
    let dir = TempDir::new().unwrap();
    let path = write(
        dir.path(),
        "notes.md",
        "# Notes\n\n## Design\nordinary prose\n",
    );

    let out = alix(&["doctor", &path]);

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stderr(&out).contains("deck init"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn doctor_reports_an_undefined_manifest_key_as_an_unknown_field_and_the_picker_shows_the_error() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "title = \"W\"\nexam = \"notes.md\"\n").unwrap();
    write(
        &ws.join("decks"),
        "facts.md",
        "---\nformat-version: 1\nid: deck-facts\n---\n## q\na\n<!-- id: card-facts1 -->\n",
    );
    let loose = write(
        dir.path(),
        "loose.md",
        "---\nexam: notes.md\n---\n## q\na\n",
    );

    let out = alix_for(dir.path(), &["doctor", ws.to_str().unwrap()]);
    assert!(!out.status.success(), "stdout: {}", stdout(&out));
    let report = format!("{}{}", stdout(&out), stderr(&out));
    assert!(
        report.contains("unknown field `exam`"),
        "the manifest key is an ordinary unknown field: {report}"
    );

    let out = alix_for(dir.path(), &["doctor", &loose]);
    let report = format!("{}{}", stdout(&out), stderr(&out));
    assert!(
        report.contains("unknown key `exam` (ignored)"),
        "the deck key is an ordinary unknown key: {report}"
    );

    let recent = alix::recent::RecentDecks::load(dir.path().join("recent.json"));
    let picker =
        alix::picker::catalog(dir.path(), &recent, &mut alix::cache::DeckCache::default()).unwrap();
    let row = picker
        .iter()
        .find(|entry| entry.path == ws)
        .expect("the workspace row");
    assert!(
        row.error
            .as_deref()
            .is_some_and(|error| error.contains("unknown field `exam`")),
        "the picker row carries the parse message: {:?}",
        row.error
    );
    assert!(row.members.is_empty(), "no member is listed");
}

#[test]
fn doctor_names_a_decks_cite_roots_by_their_keys() {
    let dir = TempDir::new().unwrap();
    std::fs::create_dir(dir.path().join("book")).unwrap();
    let path = write(
        dir.path(),
        "deck.md",
        "---\ncite:\n  - rbe: book\n---\n## q\nanswer\n",
    );

    let out = alix(&["doctor", &path]);

    let printed = stdout(&out);
    assert!(
        printed.contains("  cite:     rbe: book"),
        "cite line: {printed}"
    );
    assert!(!printed.contains("sources:"), "no sources label: {printed}");
}

#[test]
fn doctor_shows_what_a_member_deck_inherits_from_its_workspace() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::create_dir_all(ws.join("sources")).unwrap();
    std::fs::create_dir_all(ws.join("own")).unwrap();
    std::fs::write(
        ws.join("alix.toml"),
        "title = \"W\"\n[defaults]\nreveal = \"line\"\n[cite]\nsrc = \"sources\"\n",
    )
    .unwrap();
    let path = write(
        &ws.join("decks"),
        "deck.md",
        "---\ncite:\n  - mine: own\n---\n## q\nanswer\n",
    );

    let out = alix(&["doctor", &path]);

    let printed = stdout(&out);
    assert!(
        printed.contains("  settings: reveal: line (workspace)"),
        "settings line: {printed}"
    );
    assert!(
        printed.contains("  cite:     mine: own, src: sources (workspace)"),
        "cite line: {printed}"
    );
}

#[test]
fn deck_import_writes_a_deck_from_tsv() {
    let dir = TempDir::new().unwrap();
    let decks = dir.path().join("decks");
    std::fs::create_dir(&decks).unwrap();
    let tsv = write(
        dir.path(),
        "cards.tsv",
        "Capital of Japan?\tTokyo\nCapital of Italy?\tRome\n",
    );
    let out = alix_for(&decks, &["deck", "import", &tsv, "--output", "geo"]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("Imported 2 cards into"),
        "{}",
        stdout(&out)
    );
}

#[test]
fn deck_import_output_cannot_escape_the_selected_decks_root() {
    let dir = TempDir::new().unwrap();
    let decks = dir.path().join("decks");
    std::fs::create_dir_all(&decks).unwrap();
    let tsv = write(dir.path(), "cards.tsv", "front\tback\n");
    let out = alix_for(&decks, &["deck", "import", &tsv, "--output", "../escaped"]);

    assert!(!out.status.success(), "an escaping output was accepted");
    assert!(stderr(&out).contains("escapes"), "{}", stderr(&out));
    assert!(!dir.path().join("escaped.md").exists());
}

#[test]
fn deck_import_print_flag_prints_without_writing() {
    let dir = TempDir::new().unwrap();
    let tsv = write(dir.path(), "cards.tsv", "Q1\tA1\n");
    let out = alix(&["deck", "import", &tsv, "--print"]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert_eq!("## Q1\nA1\n\n", stdout(&out));
    assert!(
        stderr(&out).contains("cards, not written; --print"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn deck_import_into_a_workspace_lands_there() {
    let dir = TempDir::new().unwrap();
    let tsv = write(dir.path(), "cards.tsv", "Q1\tA1\n");
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    let out = alix_for(
        dir.path(),
        &[
            "deck",
            "import",
            &tsv,
            "--workspace",
            ws.to_str().unwrap(),
            "--output",
            "geo",
        ],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(ws.join("decks/geo.md").is_file());
}

#[test]
fn deck_import_refuses_to_clobber_without_force_then_force_overwrites() {
    let dir = TempDir::new().unwrap();
    let tsv = write(dir.path(), "cards.tsv", "Q1\tA1\n");
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    let args = [
        "deck",
        "import",
        &tsv,
        "--workspace",
        ws.to_str().unwrap(),
        "--output",
        "geo",
    ];
    let first = alix_for(dir.path(), &args);
    assert!(first.status.success(), "stderr: {}", stderr(&first));
    let placed = std::fs::read_to_string(ws.join("decks/geo.md")).unwrap();

    let second = alix_for(dir.path(), &args);
    assert!(!second.status.success());
    assert!(
        stderr(&second).contains("already exists; pass --force to overwrite"),
        "stderr: {}",
        stderr(&second)
    );
    assert_eq!(
        placed,
        std::fs::read_to_string(ws.join("decks/geo.md")).unwrap(),
        "the deck must be untouched when --force is absent"
    );
    assert!(!ws.join("decks/geo.md.bak").exists());

    // The kept `.md.bak` proves the replace protocol ran; a plain overwrite
    // leaves none.
    let mut forced = args.to_vec();
    forced.push("--force");
    let third = alix_for(dir.path(), &forced);
    assert!(third.status.success(), "stderr: {}", stderr(&third));
    assert_eq!(
        placed,
        std::fs::read_to_string(ws.join("decks/geo.md.bak")).unwrap()
    );
}

#[test]
fn a_second_forced_import_retires_the_overwritten_backups_sources() {
    let dir = TempDir::new().unwrap();
    let source = dir.path().join("source");
    std::fs::create_dir_all(&source).unwrap();
    write(&source, "a.md", "alpha evidence\n");
    let reply = "# Alpha\n\n## Alpha?\nAlpha.\n\n=== sources ===\n[{\"topic\":\"Alpha\",\"sources\":[{\"path\":\"a.md\"}]}]\n";
    let cli = fake_claude(dir.path(), reply);
    let workspace = dir.path().join("workspace");
    std::fs::create_dir_all(workspace.join("decks")).unwrap();
    std::fs::write(workspace.join("alix.toml"), "").unwrap();
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let generated = alix_for_with_settings(
        &workspace,
        &settings,
        &[
            "deck",
            "generate",
            source.to_str().unwrap(),
            "--into",
            workspace.to_str().unwrap(),
            "--output",
            "geo",
        ],
    );
    assert!(
        generated.status.success(),
        "fixture generation: {}",
        stderr(&generated)
    );
    let deck = workspace.join("decks/geo.md");
    let original = alix::deck::Deck::load(&deck).unwrap().deck_token.unwrap();
    let original_sources = workspace.join("sources").join(&original);
    assert!(
        original_sources.is_dir(),
        "fixture: generated sources exist"
    );

    for (step, cards) in [("first", "Q1\tA1\n"), ("second", "Q2\tA2\n")] {
        let tsv = write(dir.path(), &format!("{step}.tsv"), cards);
        let imported = alix_for(
            &workspace,
            &[
                "deck",
                "import",
                &tsv,
                "--workspace",
                workspace.to_str().unwrap(),
                "--output",
                "geo",
                "--force",
            ],
        );
        assert!(
            imported.status.success(),
            "{step} forced import: {}",
            stderr(&imported)
        );
        if step == "first" {
            assert!(
                original_sources.is_dir(),
                "the generated deck's sources stay while its backup exists"
            );
        }
    }

    assert!(
        !original_sources.exists(),
        "the second import overwrote the generated backup, so its sources must retire"
    );
}

// ── `alix deck remove` / `alix deck restore` ─────────────────────────────────

fn imported_workspace_deck(dir: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let tsv = write(dir, "cards.tsv", "Q1\tA1\n");
    let ws = dir.join("ws");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    let imported = alix_for(
        dir,
        &[
            "deck",
            "import",
            &tsv,
            "--workspace",
            ws.to_str().unwrap(),
            "--output",
            "geo",
        ],
    );
    assert!(imported.status.success(), "stderr: {}", stderr(&imported));
    let deck = ws.join("decks/geo.md");
    (ws, deck)
}

#[test]
fn deck_remove_without_yes_refuses_headless_and_touches_nothing() {
    let dir = TempDir::new().unwrap();
    let (ws, deck) = imported_workspace_deck(dir.path());

    let out = alix_for(&ws, &["deck", "remove", deck.to_str().unwrap()]);

    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("refusing without a terminal"),
        "stderr: {}",
        stderr(&out)
    );
    assert!(
        !stdout(&out).contains("warning: required by"),
        "stdout: {}",
        stdout(&out)
    );
    assert!(deck.exists(), "nothing may be removed without confirmation");
}

#[test]
fn deck_remove_with_yes_deletes_the_deck_and_its_backups() {
    let dir = TempDir::new().unwrap();
    let (ws, deck) = imported_workspace_deck(dir.path());
    let tsv2 = write(dir.path(), "cards2.tsv", "Q2\tA2\n");
    let replaced = alix_for(
        &ws,
        &[
            "deck",
            "import",
            &tsv2,
            "--workspace",
            ws.to_str().unwrap(),
            "--output",
            "geo",
            "--force",
        ],
    );
    assert!(replaced.status.success(), "stderr: {}", stderr(&replaced));
    assert!(
        ws.join("decks/geo.md.bak").exists(),
        "fixture: a bak exists"
    );

    let out = alix_for(&ws, &["deck", "remove", deck.to_str().unwrap(), "--yes"]);

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("cannot be undone") || stdout(&out).contains("nothing was backed up"),
        "the removal names its finality: {}",
        stdout(&out)
    );
    assert!(!deck.exists(), "deck gone");
    assert!(!ws.join("decks/geo.md.bak").exists(), "backup gone too");
}

#[test]
fn deck_restore_round_trips_a_forced_import() {
    let dir = TempDir::new().unwrap();
    let (ws, deck) = imported_workspace_deck(dir.path());
    let original = std::fs::read_to_string(&deck).unwrap();
    let tsv2 = write(dir.path(), "cards2.tsv", "Q2\tA2\n");
    let replaced = alix_for(
        &ws,
        &[
            "deck",
            "import",
            &tsv2,
            "--workspace",
            ws.to_str().unwrap(),
            "--output",
            "geo",
            "--force",
        ],
    );
    assert!(replaced.status.success(), "stderr: {}", stderr(&replaced));
    let replacement = std::fs::read_to_string(&deck).unwrap();
    assert_ne!(
        original, replacement,
        "fixture: the replace changed the deck"
    );

    let restored = alix_for(&ws, &["deck", "restore", deck.to_str().unwrap()]);
    assert!(restored.status.success(), "stderr: {}", stderr(&restored));
    assert!(
        stdout(&restored).contains("deck: swapped"),
        "restore reports which file side moved: {}",
        stdout(&restored)
    );
    assert_eq!(
        original,
        std::fs::read_to_string(&deck).unwrap(),
        "the original deck text is live again"
    );
    assert_eq!(
        replacement,
        std::fs::read_to_string(ws.join("decks/geo.md.bak")).unwrap(),
        "the replacement is preserved as the new backup"
    );

    let again = alix_for(&ws, &["deck", "restore", deck.to_str().unwrap()]);
    assert!(again.status.success(), "stderr: {}", stderr(&again));
    assert_eq!(
        replacement,
        std::fs::read_to_string(&deck).unwrap(),
        "restore is its own inverse"
    );
}

#[test]
fn doctor_reports_backup_files_and_the_flag_deletes_them_after_confirmation() {
    let dir = TempDir::new().unwrap();
    let (ws, _deck) = imported_workspace_deck(dir.path());
    let tsv2 = write(dir.path(), "cards2.tsv", "Q2\tA2\n");
    let replaced = alix_for(
        &ws,
        &[
            "deck",
            "import",
            &tsv2,
            "--workspace",
            ws.to_str().unwrap(),
            "--output",
            "geo",
            "--force",
        ],
    );
    assert!(replaced.status.success(), "stderr: {}", stderr(&replaced));
    let bak = ws.join("decks/geo.md.bak");
    assert!(bak.exists(), "fixture: a backup exists");

    // The report: a warning-grade finding naming both remedies, exit still 0.
    let report = alix_for(&ws, &["doctor", ws.to_str().unwrap()]);
    assert!(
        report.status.success(),
        "backups warn, never fail: stderr: {}",
        stderr(&report)
    );
    let out = stdout(&report);
    assert!(out.contains("backup file(s)"), "stdout: {out}");
    assert!(out.contains("deck restore"), "stdout: {out}");
    assert!(out.contains("--remove-backup-files"), "stdout: {out}");

    // The flag without --yes refuses headless and deletes nothing.
    let refused = alix_for(
        &ws,
        &["doctor", ws.to_str().unwrap(), "--remove-backup-files"],
    );
    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains("refusing without a terminal"),
        "stderr: {}",
        stderr(&refused)
    );
    assert!(bak.exists(), "nothing deleted without confirmation");

    // With --yes it deletes and says so; a rerun reports a clean tree.
    let cleaned = alix_for(
        &ws,
        &[
            "doctor",
            ws.to_str().unwrap(),
            "--remove-backup-files",
            "--yes",
        ],
    );
    assert!(cleaned.status.success(), "stderr: {}", stderr(&cleaned));
    assert!(
        stdout(&cleaned).contains("Deleted 1 backup file(s)."),
        "stdout: {}",
        stdout(&cleaned)
    );
    assert!(!bak.exists(), "the backup is gone");
    let again = alix_for(
        &ws,
        &[
            "doctor",
            ws.to_str().unwrap(),
            "--remove-backup-files",
            "--yes",
        ],
    );
    assert!(
        stdout(&again).contains("No backup files"),
        "stdout: {}",
        stdout(&again)
    );
}

#[test]
fn deck_remove_then_restore_is_a_clean_error() {
    let dir = TempDir::new().unwrap();
    let (ws, deck) = imported_workspace_deck(dir.path());
    let removed = alix_for(&ws, &["deck", "remove", deck.to_str().unwrap(), "--yes"]);
    assert!(removed.status.success(), "stderr: {}", stderr(&removed));

    let out = alix_for(&ws, &["deck", "restore", deck.to_str().unwrap()]);

    assert!(
        !out.status.success(),
        "a removed deck has no backups to swap"
    );
    assert!(
        stderr(&out).contains("geo.md.bak"),
        "the error names the missing backup: {}",
        stderr(&out)
    );
}

// ── `alix workspace init` ────────────────────────────────────────────────────

#[test]
fn workspace_init_on_an_existing_workspace_errors() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path().join("fresh");
    let first = alix_for(dir.path(), &["workspace", "init", ws.to_str().unwrap()]);
    assert!(first.status.success(), "stderr: {}", stderr(&first));
    let deck = write(&ws, "a.md", "## q\na\n");
    let initialized = alix_for(dir.path(), &["deck", "init", &deck]);
    assert!(
        initialized.status.success(),
        "stderr: {}",
        stderr(&initialized)
    );
    let second = alix_for(dir.path(), &["workspace", "init", ws.to_str().unwrap()]);
    assert!(!second.status.success());
    assert!(
        stderr(&second).contains("is already a workspace"),
        "stderr: {}",
        stderr(&second)
    );
}

#[test]
fn workspace_update_previews_then_applies_without_a_second_backend_call() {
    let dir = TempDir::new().unwrap();
    // Staging canonicalizes the workspace root; on macOS the raw tempdir path
    // traverses /var -> /private/var, so the embedded `cite:` root must be the
    // canonical form or the preserved-root comparison spuriously differs.
    let root = dir.path().canonicalize().unwrap();
    let workspace = root.join("workspace");
    let source = root.join("source");
    std::fs::create_dir_all(workspace.join("decks")).unwrap();
    std::fs::create_dir(&source).unwrap();
    std::fs::write(workspace.join("alix.toml"), "").unwrap();
    std::fs::write(source.join("facts.rs"), "old\nnew\n").unwrap();
    let deck = workspace.join("decks/facts.md");
    std::fs::write(
        &deck,
        format!(
            "---\nformat-version: 1\nid: \"deck-deck1\"\ncite:\n  - src: {0}\n---\n## Old?\nold\n<!-- at: src:facts.rs:1 -->\n<!-- id: card-oldcard -->\n",
            alix::parser::yaml_quote(source.to_str().unwrap())
        ),
    )
    .unwrap();
    alix::assets::freeze_member(&deck).unwrap();
    let proposal = format!(
        "---\nformat-version: 1\nid: \"deck-deck1\"\ncite:\n  - src: {0}\n---\n## New?\nnew\n<!-- at: src:facts.rs:2 -->\n",
        alix::parser::yaml_quote(source.to_str().unwrap())
    );
    let cli = fake_claude(dir.path(), &proposal);
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let preview = alix_for_with_settings(
        &workspace,
        &settings,
        &["workspace", "update", workspace.to_str().unwrap()],
    );

    assert!(preview.status.success(), "stderr: {}", stderr(&preview));
    assert!(
        stdout(&preview).contains("1 retired, 1 new"),
        "stdout: {}",
        stdout(&preview)
    );
    assert!(
        alix::deck::Deck::load(&deck)
            .unwrap()
            .cards
            .iter()
            .any(|card| card.id().as_deref() == Some("card-oldcard"))
    );
    std::fs::remove_file(&cli).unwrap();

    let applied = alix_for(
        &workspace,
        &[
            "workspace",
            "update",
            workspace.to_str().unwrap(),
            "--apply",
        ],
    );

    assert!(applied.status.success(), "stderr: {}", stderr(&applied));
    let updated = alix::deck::Deck::load(&deck).unwrap();
    assert_eq!("New?", updated.cards[0].front);
    assert_ne!(Some("card-oldcard"), updated.cards[0].id().as_deref());
    assert!(!alix::workspace_update::staging_path(&workspace).exists());
}

#[test]
fn workspace_update_discard_leaves_the_workspace_untouched() {
    let dir = TempDir::new().unwrap();
    let workspace = dir.path().join("workspace");
    std::fs::create_dir(&workspace).unwrap();
    std::fs::write(workspace.join("alix.toml"), "").unwrap();
    let staging = alix::workspace_update::staging_path(&workspace);
    std::fs::create_dir(&staging).unwrap();
    std::fs::write(staging.join("proposal"), "candidate").unwrap();

    let out = alix_for(
        &workspace,
        &[
            "workspace",
            "update",
            workspace.to_str().unwrap(),
            "--discard",
        ],
    );

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(!staging.exists());
    assert!(workspace.join("alix.toml").is_file());
}

// ── `alix reset`: remaining branches ─────────────────────────────────────────

#[test]
fn reset_without_target_or_flags_errors() {
    let dir = TempDir::new().unwrap();
    let out = alix_for(dir.path(), &["reset"]);
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("name a deck, folder, or workspace to reset"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn reset_all_on_an_empty_store_reports_nothing_to_reset() {
    let dir = TempDir::new().unwrap();
    let out = alix_for(dir.path(), &["reset", "--all", "--yes"]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("No stored progress to reset."),
        "{}",
        stdout(&out)
    );
}

#[test]
fn reset_by_token_card_id_without_a_target() {
    let dir = TempDir::new().unwrap();
    let deck = write(dir.path(), "math.md", VALID_DECK);
    let card_id = alix::deck::Deck::load(&deck).unwrap().cards[0]
        .id()
        .unwrap();
    let mut store = deck_store(&deck);
    store.get_or_insert(&card_id);
    store.save().unwrap();

    let out = alix_for(dir.path(), &["reset", "--card", &card_id, "--yes"]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("Reset 1 card(s)."),
        "{}",
        stdout(&out)
    );
}

#[test]
fn reset_by_text_query_within_a_target_resets_only_matching_cards() {
    let dir = TempDir::new().unwrap();
    let deck_text = "---\nformat-version: 1\nid: deck-geography\n---\n## Capital of Japan?\nTokyo\n<!-- id: card-gj1 -->\n\n## Largest planet?\nJupiter\n<!-- id: card-gp1 -->\n";
    let deck = write(dir.path(), "geo.md", deck_text);
    let cards = alix::parser::parse_str("geo.md", deck_text).unwrap();
    let mut store = deck_store(&deck);
    for c in &cards {
        store.get_or_insert(&c.id().unwrap());
    }
    store.save().unwrap();

    let out = alix_for(dir.path(), &["reset", &deck, "--card", "japan", "--yes"]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("Reset 1 card(s)."),
        "{}",
        stdout(&out)
    );

    let reloaded = deck_store(&deck);
    assert!(
        reloaded.get(&cards[0].id().unwrap()).is_none(),
        "the matched card should be cleared"
    );
    assert!(
        reloaded.get(&cards[1].id().unwrap()).is_some(),
        "the other card should survive"
    );
}

#[test]
fn reset_by_text_query_with_no_match_reports_nothing() {
    let dir = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "geo.md",
        "---\nformat-version: 1\nid: deck-geography\n---\n## Capital of Japan?\nTokyo\n<!-- id: card-gj1 -->\n",
    );
    let out = alix_for(
        dir.path(),
        &["reset", &deck, "--card", "nonexistent-query", "--yes"],
    );
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("No stored progress matching"),
        "{}",
        stdout(&out)
    );
}

#[cfg(unix)]
#[test]
fn sigterm_flushes_and_exits_the_server_cleanly() {
    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "d.md",
        "---\nformat-version: 1\nid: deck-sigdeck\n---\n## q\na\n<!-- id: card-sig1 -->\n",
    );
    assert!(
        alix_for(dir.path(), &["deck", "init", &deck])
            .status
            .success()
    );

    let mut child = RunningServer(
        profile_server_command(home.path(), "main", dir.path(), "", &[])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("failed to spawn the alix server"),
    );

    // Readiness: the URL line prints only after the socket is bound.
    let stdout = child.stdout.take().expect("stdout was piped");
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use std::io::BufRead;
        for line in std::io::BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if line.contains("http://") {
                let _ = ready_tx.send(());
                break;
            }
        }
    });
    ready_rx
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("the server never printed its URL");

    assert!(
        Command::new("kill")
            .arg(child.id().to_string())
            .status()
            .expect("failed to run kill")
            .success()
    );

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let status = loop {
        if let Some(status) = child.try_wait().expect("failed to poll the server") {
            break status;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the server did not exit after SIGTERM"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    assert!(
        status.success(),
        "SIGTERM must drain and exit cleanly, not kill the process: {status:?}"
    );
}

fn exchange(served: &Served, method: &str, path: &str, headers: &str, body: &str) -> (u16, String) {
    use std::io::{Read, Write};

    let mut stream = std::net::TcpStream::connect(("127.0.0.1", served.port))
        .expect("failed to connect to the served port");
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        served.token,
        body.len()
    )
    .expect("failed to send the request");
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    let response = String::from_utf8(response).unwrap();
    let status = response[9..12].parse().unwrap();
    let body = response
        .split_once("\r\n\r\n")
        .map(|(_, body)| body.to_string())
        .unwrap_or_default();
    (status, body)
}

fn set_tree_mode(root: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;

    std::fs::set_permissions(root, std::fs::Permissions::from_mode(mode)).unwrap();
    for entry in std::fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            set_tree_mode(&path, mode);
        }
    }
    std::fs::set_permissions(root, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(unix)]
#[test]
fn the_server_flushes_progress_on_each_stop_signal() {
    for (name, signal) in [
        ("SIGINT", libc::SIGINT),
        ("SIGTERM", libc::SIGTERM),
        ("SIGHUP", libc::SIGHUP),
    ] {
        let dir = TempDir::new().unwrap();
        let home = TempDir::new().unwrap();
        let deck = write(dir.path(), "d.md", VALID_DECK);
        assert!(
            alix_for(dir.path(), &["deck", "init", &deck])
                .status
                .success()
        );
        let mut child = RunningServer(
            profile_server_command(home.path(), "main", dir.path(), "", &[])
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .spawn()
                .expect("failed to spawn the alix server"),
        );
        let served = take_server_port(&mut child);

        let (status, _) = exchange(&served, "POST", "/api/select", "", r#"{"deck":"d.md"}"#);
        assert_eq!(200, status, "{name}: select");
        let (status, _) = exchange(&served, "GET", "/api/version", "", "");
        assert_eq!(
            200, status,
            "{name}: the catalog owner answered, so the select's recent-decks write is on disk"
        );
        let (_, state) = exchange(&served, "GET", "/api/state", "", "");
        let state: serde_json::Value = serde_json::from_str(&state).unwrap();
        let revision = state["study_revision"].as_u64().unwrap();

        let progress =
            alix::state::UserFiles::new(alix::workspace::root_store_path(dir.path())).progress();
        let state_root = progress.parent().unwrap().to_path_buf();
        let before = tree_bytes(&state_root);
        set_tree_mode(&state_root, 0o555);
        let (status, graded) = exchange(
            &served,
            "POST",
            "/api/grade",
            &format!("X-Alix-Study-Revision: {revision}\r\n"),
            r#"{"grade":"passed"}"#,
        );
        set_tree_mode(&state_root, 0o755);
        assert_eq!(200, status, "{name}: grade: {graded}");
        let graded: serde_json::Value = serde_json::from_str(&graded).unwrap();
        assert!(
            graded["save_error"].is_string(),
            "{name}: the grade's own save fails while the state folder is read-only: {graded}"
        );
        assert_eq!(
            before,
            tree_bytes(&state_root),
            "{name}: nothing reached the disk before the signal"
        );

        let pid = child.id() as libc::pid_t;
        assert_eq!(0, unsafe { libc::kill(pid, signal) }, "{name}: kill");
        let (exited_tx, exited_rx) = std::sync::mpsc::channel();
        let waiter = std::thread::spawn(move || {
            let _ = exited_tx.send(child.0.wait());
            child
        });
        let Ok(exited) = exited_rx.recv_timeout(std::time::Duration::from_secs(30)) else {
            unsafe { libc::kill(pid, libc::SIGKILL) };
            drop(waiter.join());
            panic!("{name}: the server did not exit");
        };
        drop(waiter.join());
        let exited = exited.unwrap();
        assert!(
            exited.success(),
            "{name}: the signal drains the server to a clean exit: {exited:?}"
        );
        assert_ne!(
            before,
            tree_bytes(&state_root),
            "{name}: the shutdown flush wrote the grade"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_bare_server_creates_the_default_instance_log_without_a_flag() {
    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    write(dir.path(), "d.md", VALID_DECK);
    let mut child = RunningServer(
        profile_server_command(home.path(), "main", dir.path(), "", &[])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("failed to spawn the alix server"),
    );

    take_server_port(&mut child);

    let state = test_state_dir(home.path());
    let names = std::fs::read_dir(&state)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".log"))
        .collect::<Vec<_>>();
    assert_eq!(1, names.len(), "state files: {names:?}");
    assert!(
        names[0].starts_with("alix-main-") && names[0].ends_with(".log"),
        "state files: {names:?}"
    );

    child.kill().expect("failed to stop the server");
    let _ = child.wait();
}

#[cfg(unix)]
#[test]
fn a_first_launch_creates_the_decks_folder_and_seeds_nothing() {
    let parent = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    let decks = parent.path().join("fresh-decks");
    let mut child = RunningServer(
        profile_server_command(home.path(), "main", &decks, "", &[])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("failed to spawn the alix server"),
    );
    let _served = take_server_port(&mut child);
    child.kill().expect("failed to stop the server");
    let _ = child.wait();

    let markdown: Vec<_> = std::fs::read_dir(&decks)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name())
                .filter(|name| name.to_string_lossy().ends_with(".md"))
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(
        (true, Vec::<std::ffi::OsString>::new()),
        (decks.is_dir(), markdown),
        "(decks folder created, markdown files in it) after a first launch"
    );
}

#[cfg(unix)]
#[test]
fn a_profile_launch_keeps_its_own_tutorial() {
    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    write(dir.path(), "d.md", VALID_DECK);
    let mut child = RunningServer(
        profile_server_command(home.path(), "x", dir.path(), "", &[])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("failed to spawn the alix server"),
    );
    let served = take_server_port(&mut child);

    let response = server_request(&served, "POST", "/api/tutorial", "");
    child.kill().expect("failed to stop the server");
    let _ = child.wait();
    let tutorial = test_state_dir(home.path()).join("tutorial");
    assert_eq!(
        (true, true, false),
        (
            response.starts_with(b"HTTP/1.1 200"),
            tutorial.join("profiles/x/tutorial.md").is_file(),
            tutorial.join("default").exists()
        ),
        "(200, the profile's tutorial, no default tutorial): {}",
        String::from_utf8_lossy(&response)
    );
}

#[cfg(unix)]
#[test]
fn selecting_a_card_writes_its_id_and_decision_to_the_normal_log() {
    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    write(dir.path(), "d.md", VALID_DECK);

    let mut child = RunningServer(
        profile_server_command(home.path(), "main", dir.path(), "", &[])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("failed to spawn the alix server"),
    );
    let served = take_server_port(&mut child);

    let response = server_request(&served, "POST", "/api/select", r#"{"deck":"d.md"}"#);
    assert!(
        response.starts_with(b"HTTP/1.1 200"),
        "response: {response:?}"
    );

    child.kill().expect("failed to stop the server");
    let _ = child.wait();
    let state = test_state_dir(home.path());
    let log_path = std::fs::read_dir(&state)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|extension| extension == "log"))
        .expect("the default instance log exists");
    let log = std::fs::read_to_string(log_path).unwrap();
    assert!(
        log.contains("target=select card=card-math1")
            && log.contains("tier=unseen")
            && log.contains("fresh=1")
            && log.contains("due=")
            && log.contains("floor=")
            && log.contains("roster=1"),
        "log: {log:?}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_log_open_failure_warns_once_without_stopping_the_server() {
    use std::io::Read;

    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    let data = TempDir::new().unwrap();
    write(dir.path(), "d.md", VALID_DECK);
    let blocked = home.path().join("state-is-a-file");
    std::fs::write(&blocked, "not a directory").unwrap();

    let mut child = RunningServer(
        profile_server_command(home.path(), "main", dir.path(), "", &[])
            .env("XDG_DATA_HOME", data.path())
            .env("XDG_STATE_HOME", &blocked)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("failed to spawn the alix server"),
    );

    take_server_port(&mut child);
    child.kill().expect("failed to stop the server");
    let _ = child.wait();
    let mut stderr = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();
    assert_eq!(
        1,
        stderr.matches("could not open the server log").count(),
        "{stderr}"
    );
}

#[cfg(unix)]
#[test]
fn the_verbose_log_contains_ids_but_no_learning_content_names_titles_or_paths() {
    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    let filename = "private-depression-notes.md";
    let title = "PRIVATE_DECK_TITLE_83YQ";
    let front = "PRIVATE_FRONT_29QW";
    let back = "PRIVATE_BACK_71JZ";
    let note = "PRIVATE_NOTE_44PX";
    let deck = format!(
        "---\nformat-version: 1\nid: deck-private83yq\ntitle: {title}\n---\n\
         ## {front}\n{back}\n\n> [!NOTE]\n> {note}\n<!-- id: card-private29qw -->\n"
    );
    write(dir.path(), filename, &deck);

    let mut child = RunningServer(
        profile_server_command(
            home.path(),
            "main",
            dir.path(),
            "",
            &["--log", "http,select"],
        )
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("failed to spawn the alix server"),
    );
    let served = take_server_port(&mut child);

    let body = format!(r#"{{"deck":"{filename}"}}"#);
    let response = server_request(&served, "POST", "/api/select", &body);
    assert!(
        response.starts_with(b"HTTP/1.1 200"),
        "response: {response:?}"
    );
    let progress = dir.path().join(".alix/progress/deck-private83yq.json");
    std::fs::remove_file(&progress).unwrap();
    std::fs::create_dir(&progress).unwrap();
    let response = server_request(&served, "GET", "/api/sync/entries", "");
    assert!(
        response.starts_with(b"HTTP/1.1 500"),
        "a progress file that is not a regular file fails the sync listing: {response:?}"
    );
    let response = String::from_utf8_lossy(&response);
    assert!(
        response.contains(r#""class":"damaged-sync-state""#)
            && response.contains(r#""remedy":"Run `alix doctor` on the computer.""#),
        "the failure body carries its class and remedy: {response}"
    );
    std::fs::remove_dir(&progress).unwrap();
    std::fs::write(dir.path().join(".alix/sync.toml"), "root_id = 5\n").unwrap();
    let response = server_request(&served, "GET", "/api/sync/entries", "");
    assert!(
        response.starts_with(b"HTTP/1.1 500"),
        "a corrupted root id fails the sync listing: {response:?}"
    );
    child.kill().expect("failed to stop the server");
    let _ = child.wait();

    let state = test_state_dir(home.path());
    let log = std::fs::read_dir(&state)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().contains(".log"))
        })
        .map(|path| std::fs::read_to_string(path).unwrap())
        .collect::<String>();
    assert!(
        log.contains("target=select card=card-private29qw"),
        "log: {log:?}"
    );
    assert!(
        log.contains(
            "kind=http method=GET area=api status=500 sync=damaged-sync-state \
             message=not a regular file: the progress file of deck deck-private83yq"
        ),
        "the progress file failure is recorded with its class and message: {log:?}"
    );
    assert!(
        log.contains(
            "kind=http method=GET area=api status=500 sync=damaged-sync-state \
             message=.alix/sync.toml: root_id must be"
        ),
        "the root identity failure is recorded with its class and message: {log:?}"
    );
    for private in [
        front,
        back,
        note,
        filename,
        "private-depression-notes",
        title,
        dir.path().to_str().unwrap(),
    ] {
        assert!(!log.contains(private), "log leaked {private:?}: {log:?}");
    }

    let reports = home.path().join("reports");
    let output = alix_env(
        &["bug-report", "--out", reports.to_str().unwrap()],
        home.path(),
        &[],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let archive = std::fs::read_dir(&reports)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .next()
        .expect("one archive");
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&archive).unwrap()).unwrap();
    let mut archived = String::new();
    for index in 0..zip.len() {
        use std::io::Read;
        let mut entry = zip.by_index(index).unwrap();
        if entry.name().unwrap().starts_with("log/") {
            entry.read_to_string(&mut archived).unwrap();
        }
    }
    for sync_row in [
        "sync=damaged-sync-state message=not a regular file: the progress file of deck deck-private83yq",
        "sync=damaged-sync-state message=.alix/sync.toml: root_id must be",
    ] {
        assert!(
            archived.contains(sync_row),
            "the bug-report archive keeps the sync failure's class and message {sync_row:?}: {archived:?}"
        );
    }
    for private in [
        front,
        back,
        note,
        filename,
        "private-depression-notes",
        title,
        dir.path().to_str().unwrap(),
    ] {
        assert!(
            !archived.contains(private),
            "archive leaked {private:?}: {archived:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn the_real_server_keeps_exactly_two_log_files_within_the_configured_cap() {
    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    write(dir.path(), "d.md", VALID_DECK);
    let mut child = RunningServer(
        profile_server_command(
            home.path(),
            "main",
            dir.path(),
            "[log]\nmax_bytes = 128\nverbose = true\n",
            &[],
        )
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("failed to spawn the alix server"),
    );
    let served = take_server_port(&mut child);

    for _ in 0..20 {
        let response = server_request(&served, "GET", "/api/version", "");
        assert!(
            response.starts_with(b"HTTP/1.1 200"),
            "response: {response:?}"
        );
    }

    // A line is written after its own response, and a rotation renames the
    // current file aside before reopening it, so a killed server is caught
    // mid-roll with one file. SIGTERM drains the workers first, which makes
    // the set on disk the writer's finished state rather than an instant.
    assert!(
        Command::new("kill")
            .arg(child.id().to_string())
            .status()
            .expect("failed to run kill")
            .success()
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while child
        .try_wait()
        .expect("failed to poll the server")
        .is_none()
    {
        assert!(
            std::time::Instant::now() < deadline,
            "the server did not drain after SIGTERM"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    let mut logs = std::fs::read_dir(test_state_dir(home.path()))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().contains(".log"))
        })
        .collect::<Vec<_>>();
    logs.sort();
    assert_eq!(
        2,
        logs.len(),
        "20 requests at a 128 byte cap keep one live file and one rolled: {logs:?}"
    );
    assert!(
        logs.iter()
            .any(|path| path.extension().is_some_and(|e| e == "1")),
        "the second file is the rolled one: {logs:?}"
    );
    for path in logs {
        assert!(
            std::fs::metadata(&path).unwrap().len() <= 128,
            "oversized: {path:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn the_http_log_prints_a_timing_line_for_a_served_request() {
    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "d.md",
        "---\nformat-version: 1\nid: deck-httplog\n---\n## q\na\n<!-- id: card-hl1 -->\n",
    );
    assert!(
        alix_for(dir.path(), &["deck", "init", &deck])
            .status
            .success()
    );

    let mut child = RunningServer(
        profile_server_command(home.path(), "main", dir.path(), "", &["--log", "http"])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("failed to spawn the alix server"),
    );

    let served = take_server_port(&mut child);

    let stderr = child.stderr.take().expect("stderr was piped");
    let (log_tx, log_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use std::io::BufRead;
        for line in std::io::BufReader::new(stderr).lines() {
            let Ok(line) = line else { break };
            if line.contains("target=http") {
                let _ = log_tx.send(line);
                break;
            }
        }
    });

    server_request(&served, "GET", "/", "");

    let log_line = log_rx
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("no HTTP timing line reached stderr for the request");
    assert!(
        log_line.contains("at=") && log_line.contains("took=") && !log_line.contains("w="),
        "the timing line carries at= and took=, and no worker: {log_line}"
    );
    assert!(
        !log_line.contains("GET") && !log_line.contains('/'),
        "{log_line}"
    );

    child.kill().expect("failed to stop the server");
    let _ = child.wait();
}

#[test]
fn generate_trace_keeps_a_silent_backends_full_trace_budget() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    write(dir.path(), "notes.md", "some source material\n");
    let reply = dir.path().join("reply.txt");
    std::fs::write(
        &reply,
        "## what it is\nsome point\n<!-- at: src:notes.md:1 -->\n",
    )
    .unwrap();
    let cli = dir.path().join("fake-gemini");
    std::fs::write(
        &cli,
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\ncat >/dev/null\nsleep 2\ncat {}\n",
            reply.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let settings = format!(
        "[ask]\nbackend = \"gemini\"\ncommand = \"{}\"\n\
         [trace]\ntimeout_secs = 20\n\
         [generate]\nidle_timeout_secs = 1\n",
        cli.display()
    );
    install_profile_fixture(home.path(), "main", dir.path(), &settings);
    let out_path = dir.path().join("trace.md");

    let out = alix_in(
        dir.path(),
        home.path(),
        &[
            "deck",
            "generate",
            dir.path().to_str().unwrap(),
            "--trace",
            "--output",
            out_path.to_str().unwrap(),
        ],
    );

    assert!(
        out.status.success(),
        "a backend alix never puts in a streaming mode must keep its [trace] budget: {}",
        stderr(&out)
    );
}

#[test]
fn workspace_update_stops_a_wedged_provider_at_the_inactivity_limit() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let workspace = root.join("workspace");
    let source = root.join("source");
    std::fs::create_dir_all(workspace.join("decks")).unwrap();
    std::fs::create_dir(&source).unwrap();
    std::fs::write(workspace.join("alix.toml"), "").unwrap();
    std::fs::write(source.join("facts.rs"), "old\nnew\n").unwrap();
    let deck = workspace.join("decks/facts.md");
    std::fs::write(
        &deck,
        format!(
            "---\nformat-version: 1\nid: \"deck-deck1\"\ncite:\n  - src: {0}\n---\n## Old?\nold\n<!-- at: src:facts.rs:1 -->\n<!-- id: card-oldcard -->\n",
            alix::parser::yaml_quote(source.to_str().unwrap())
        ),
    )
    .unwrap();
    alix::assets::freeze_member(&deck).unwrap();

    let cli = dir.path().join("wedged-claude");
    std::fs::write(
        &cli,
        "#!/bin/sh\nPATH=/usr/bin:/bin\ncat >/dev/null\nexec sleep 600\n",
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let settings = format!(
        "[ask]\ncommand = \"{}\"\n[generate]\ntimeout_secs = 3\nidle_timeout_secs = 1\n",
        cli.display()
    );
    let out = alix_for_with_settings(
        &workspace,
        &settings,
        &["workspace", "update", workspace.to_str().unwrap()],
    );

    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("made no progress"),
        "`workspace update` must honour the inactivity limit: {}",
        stderr(&out)
    );
}

#[test]
fn generate_reports_the_providers_own_error_not_the_raw_event_stream() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new().unwrap();
    let stream = dir.path().join("stream.jsonl");
    std::fs::write(
        &stream,
        concat!(
            r#"{"type":"system","subtype":"hook_started","hook_id":"05cd5ae8","hook_name":"SessionStart:startup","hook_event":"SessionStart","uuid":"108cbf45","session_id":"57d5cf05"}"#,
            "\n",
            r#"{"type":"system","subtype":"init","session_id":"57d5cf05","tools":["Read","WebFetch"]}"#,
            "\n",
            r#"{"type":"result","subtype":"success","is_error":true,"result":"There is an issue with the selected model (no-such-model). It may not exist or you may not have access to it."}"#,
            "\n",
        ),
    )
    .unwrap();
    let cli = dir.path().join("fake-claude");
    std::fs::write(
        &cli,
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\ncat >/dev/null\ncat {}\nexit 1\n",
            stream.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let settings = format!("[ask]\ncommand = \"{}\"\n", cli.display());
    let out = alix_for_with_settings(
        dir.path(),
        &settings,
        &["deck", "generate", "https://example.org/page", "--print"],
    );

    assert!(!out.status.success(), "the run must fail");
    assert!(
        stderr(&out).contains("issue with the selected model"),
        "the provider's own error must be reported: {}",
        stderr(&out)
    );
    assert!(
        !stderr(&out).contains("hook_started"),
        "the raw event stream must not be the failure detail: {}",
        stderr(&out)
    );
}

#[test]
fn a_zero_inactivity_limit_does_not_break_every_generation() {
    let dir = TempDir::new().unwrap();
    let cli = fake_claude(dir.path(), "## Generated Q\nGenerated A\n");
    let settings = format!("[ask]\ncommand = \"{cli}\"\n[generate]\nidle_timeout_secs = 0\n");
    let out = alix_for_with_settings(
        dir.path(),
        &settings,
        &["deck", "generate", "https://example.org/page", "--print"],
    );

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(stdout(&out).contains("## Generated Q"), "{}", stdout(&out));
}

#[test]
fn a_wedged_unstructured_backend_still_stops_at_the_inactivity_limit() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new().unwrap();
    let cli = dir.path().join("wedged-gemini");
    std::fs::write(
        &cli,
        "#!/bin/sh\nPATH=/usr/bin:/bin\ncat >/dev/null\nsleep 30\n",
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let settings = format!(
        "[ask]\nbackend = \"gemini\"\ncommand = \"{}\"\n\
         [generate]\ntimeout_secs = 6\nidle_timeout_secs = 1\n",
        cli.display()
    );
    let out_path = dir.path().join("deck.md");

    let started = std::time::Instant::now();
    let out = alix_for_with_settings(
        dir.path(),
        &settings,
        &[
            "deck",
            "generate",
            "https://example.org/page",
            "--output",
            out_path.to_str().unwrap(),
        ],
    );
    let elapsed = started.elapsed();

    assert!(!out.status.success(), "the wedged run somehow succeeded");
    assert!(
        elapsed < std::time::Duration::from_secs(4),
        "an unstructured backend has no inactivity guard, so a wedged provider \
         runs to the absolute limit: gave up after {:?}, not the 1s inactivity \
         limit; with the shipped default that is 3600s where the parent commit \
         stopped at 300s. stderr: {}",
        elapsed,
        stderr(&out)
    );
}

// A prerequisite that fails must fail before the backend is spawned: a paid
// generation should never be spent on a workspace that does not exist or a
// deck that is already there. The fake backend leaves a marker when it runs,
// so "was the model called" is observable rather than inferred.
#[test]
fn a_failed_prerequisite_never_reaches_the_backend() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new().unwrap();
    let marker = dir.path().join("backend-was-called");
    let cli = dir.path().join("fake-claude");
    std::fs::write(
        &cli,
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\ncat >/dev/null\ntouch {}\necho '## q'\necho a\n",
            marker.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let settings = format!(
        "[ask]\nbackend = \"claude\"\ncommand = \"{}\"\n",
        cli.display()
    );

    let existing = dir.path().join("taken.md");
    std::fs::write(&existing, "## q <!-- id: card-taken1 -->\na\n").unwrap();

    for (shape, extra) in [
        (
            "a workspace that does not exist",
            vec![
                "--workspace".to_string(),
                dir.path().join("no-such-workspace").display().to_string(),
            ],
        ),
        (
            "a deck that already exists",
            vec!["--output".to_string(), existing.display().to_string()],
        ),
    ] {
        let _ = std::fs::remove_file(&marker);
        let mut argv = vec![
            "generate".to_string(),
            "deck".to_string(),
            "https://example.org/page".to_string(),
        ];
        argv.extend(extra);
        let out = alix_for_with_settings(
            dir.path(),
            &settings,
            &argv.iter().map(String::as_str).collect::<Vec<_>>(),
        );

        assert!(
            !out.status.success(),
            "{shape}: the run succeeded instead of refusing: {}",
            stderr(&out)
        );
        assert!(
            !marker.exists(),
            "{shape}: the backend was spawned before the prerequisite was checked, \
             so a paid call was spent on a run that could never succeed. stderr: {}",
            stderr(&out)
        );
    }
}

/// One law over every diagram inconsistency doctor can name: each row is a
/// deck manufactured into exactly one bad state (objects are content-addressed
/// by the lib, no renderer involved), and each expected fragment must appear.
#[test]
fn doctor_reports_every_diagram_inconsistency() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    let decks = ws.join("decks");
    std::fs::create_dir(&decks).unwrap();

    let fence = "```mermaid\nflowchart LR\n A-->B\n```";
    let print = alix::diagram::fingerprint("flowchart LR\n A-->B");
    let png_bytes = b"not-really-png".to_vec();
    let png = alix::assets::object_name(&png_bytes, "png");
    let geometry_for = |raster: &str| {
        serde_json::to_vec(&alix::diagram::DiagramGeometry {
            image: raster.to_string(),
            image_width: 2,
            image_height: 2,
            logical_width: 1,
            logical_height: 1,
            labels: Vec::new(),
        })
        .unwrap()
    };
    let good_geometry_bytes = geometry_for(&png);
    let good_geometry = alix::assets::object_name(&good_geometry_bytes, "json");
    let other_png = alix::assets::object_name(b"other", "png");
    let bad_geometry_bytes = geometry_for(&other_png);
    let bad_geometry = alix::assets::object_name(&bad_geometry_bytes, "json");

    let stamp = |print: &str, geometry: &str| {
        format!("<!-- diagram: fingerprint: {print} asset: {png} geometry: {geometry} -->")
    };
    let orphan_stamp = stamp(&alix::diagram::fingerprint("gone"), &good_geometry);
    let current_stamp = stamp(&print, &good_geometry);
    let disagree_stamp = stamp(&print, &bad_geometry);

    let labeled_interior = "flowchart LR\n  Cache[store] --> B[Cache]";
    let labeled_fence = format!("```mermaid\n{labeled_interior}\n```");
    let labeled_print = alix::diagram::fingerprint(labeled_interior);
    let labeled_geometry_for = |ranges: [(u32, u32); 2]| {
        let label = |id: &str, text: &str, (start, end): (u32, u32)| alix::diagram::GeometryLabel {
            id: id.into(),
            text: text.into(),
            source: alix::diagram::LabelSource::Range { start, end },
            bounds: alix::diagram::PixelBox {
                x: 1,
                y: 1,
                width: 2,
                height: 2,
            },
        };
        serde_json::to_vec(&alix::diagram::DiagramGeometry {
            image: png.clone(),
            image_width: 2,
            image_height: 2,
            logical_width: 1,
            logical_height: 1,
            labels: vec![
                label("Cache", "store", ranges[0]),
                label("B", "Cache", ranges[1]),
            ],
        })
        .unwrap()
    };
    let store_at = labeled_interior.find("store").unwrap() as u32;
    let cache_at = labeled_interior.rfind("Cache").unwrap() as u32;
    let bind_geometry_bytes =
        labeled_geometry_for([(store_at, store_at + 5), (cache_at, cache_at + 5)]);
    let bind_geometry = alix::assets::object_name(&bind_geometry_bytes, "json");
    let range_geometry_bytes = labeled_geometry_for([(store_at, store_at + 5), (0, 9999)]);
    let range_geometry = alix::assets::object_name(&range_geometry_bytes, "json");
    let bind_stamp = stamp(&labeled_print, &bind_geometry);
    let range_stamp = stamp(&labeled_print, &range_geometry);

    let rows: [(&str, String, &str); 9] = [
        (
            "clean",
            format!("## q\n{fence}\n{current_stamp}\nanswer\n"),
            "",
        ),
        (
            "orphan",
            format!("## q\nanswer\n{orphan_stamp}\n"),
            "attached to no fence",
        ),
        (
            "stale",
            format!("## q\n```mermaid\nflowchart LR\n A-->EDITED\n```\n{current_stamp}\nanswer\n"),
            "is stale",
        ),
        (
            "disagree",
            format!("## q\n{fence}\n{disagree_stamp}\nanswer\n"),
            "the geometry names image",
        ),
        ("unfrozen", format!("## q\n{fence}\nanswer\n"), "not frozen"),
        (
            "unclosed",
            "## q\nanswer\n```mermaid\nflowchart LR\n".to_string(),
            "unclosed mermaid fence",
        ),
        (
            "missing",
            format!("## q\n{fence}\n{current_stamp}\nanswer\n"),
            "image `asset-",
        ),
        (
            "spanbind",
            format!("## q\n{labeled_fence}\n{bind_stamp}\n<!-- blank: span hidden=\"Cache\" -->\n"),
            "does not cover a diagram label",
        ),
        (
            "badrange",
            format!(
                "## q\n{labeled_fence}\n{range_stamp}\n<!-- blank: span hidden=\"Cache\" occurrence=2 -->\n"
            ),
            "invalid source range",
        ),
    ];
    for (name, body, _) in &rows {
        write(
            &decks,
            &format!("{name}.md"),
            &format!("---\nformat-version: 1\nid: \"deck-{name}\"\n---\n{body}"),
        );
        let owned = ws.join(format!("assets/deck-{name}"));
        std::fs::create_dir_all(&owned).unwrap();
        if *name != "missing" {
            std::fs::write(owned.join(&png), &png_bytes).unwrap();
        }
        std::fs::write(owned.join(&good_geometry), &good_geometry_bytes).unwrap();
        std::fs::write(owned.join(&bad_geometry), &bad_geometry_bytes).unwrap();
        std::fs::write(owned.join(&bind_geometry), &bind_geometry_bytes).unwrap();
        std::fs::write(owned.join(&range_geometry), &range_geometry_bytes).unwrap();
    }

    let out = alix_for(ws, &["doctor", ws.to_str().unwrap()]);
    let err = stderr(&out);
    for (name, _, fragment) in &rows {
        let deck = format!("{name}.md");
        let lines: Vec<&str> = err.lines().filter(|line| line.contains(&deck)).collect();
        if fragment.is_empty() {
            let findings: Vec<&&str> = lines
                .iter()
                .filter(|line| {
                    rows.iter()
                        .any(|(_, _, f)| !f.is_empty() && line.contains(f))
                })
                .collect();
            assert!(
                findings.is_empty(),
                "row {name}: a consistent deck has no diagram finding: {findings:?}"
            );
        } else {
            assert!(
                lines.iter().any(|line| line.contains(fragment)),
                "row {name}: expected `{fragment}` on its own deck's lines:\n{err}"
            );
        }
    }
    assert!(
        !out.status.success(),
        "the inconsistency and missing-raster rows are errors"
    );
}

/// The repair flag's binary contract: an orphan stamp is deleted, the file
/// stays parseable, and a second run has nothing to do. No renderer exists
/// on PATH, proving a fully repaired deck never needs one.
#[test]
fn doctor_repair_diagrams_removes_orphans_idempotently() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    let decks = ws.join("decks");
    std::fs::create_dir(&decks).unwrap();
    let png_bytes = b"png-bytes".to_vec();
    let png = alix::assets::object_name(&png_bytes, "png");
    let geometry_bytes = serde_json::to_vec(&alix::diagram::DiagramGeometry {
        image: png.clone(),
        image_width: 2,
        image_height: 2,
        logical_width: 1,
        logical_height: 1,
        labels: Vec::new(),
    })
    .unwrap();
    let geometry = alix::assets::object_name(&geometry_bytes, "json");
    let deck = write(
        &decks,
        "orphan.md",
        &format!(
            "---\nformat-version: 1\nid: \"deck-orphan\"\n---\n## q\nanswer\n<!-- diagram: fingerprint: {} asset: {png} geometry: {geometry} -->\n",
            alix::diagram::fingerprint("gone")
        ),
    );
    let owned = ws.join("assets/deck-orphan");
    std::fs::create_dir_all(&owned).unwrap();
    std::fs::write(owned.join(&png), &png_bytes).unwrap();
    std::fs::write(owned.join(&geometry), &geometry_bytes).unwrap();

    let out = alix(&["doctor", "--repair-diagrams", &deck]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("removed 1 orphan diagram stamp"),
        "{}",
        stdout(&out)
    );
    let repaired = std::fs::read_to_string(&deck).unwrap();
    assert!(!repaired.contains("<!-- diagram:"), "{repaired}");

    let out = alix(&["doctor", "--repair-diagrams", &deck]);
    assert!(out.status.success());
    assert!(
        !stdout(&out).contains("removed"),
        "a second run has nothing to remove: {}",
        stdout(&out)
    );
}

#[test]
fn doctor_rejects_corrupt_diagram_objects_in_a_sourceless_deck() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    let decks = ws.join("decks");
    std::fs::create_dir(&decks).unwrap();
    let token = "00000000000000000000000000";
    let expected_png = b"expected-png";
    let png = alix::assets::object_name(expected_png, "png");
    let geometry_bytes = serde_json::to_vec(&alix::diagram::DiagramGeometry {
        image: png.clone(),
        image_width: 2,
        image_height: 2,
        logical_width: 1,
        logical_height: 1,
        labels: Vec::new(),
    })
    .unwrap();
    let geometry = alix::assets::object_name(&geometry_bytes, "json");
    let source = "flowchart LR\n A-->B";
    write(
        &decks,
        "corrupt.md",
        &format!(
            "---\nformat-version: 1\nid: \"deck-{token}\"\n---\n## q\n```mermaid\n{source}\n```\n<!-- diagram: fingerprint: {} asset: {png} geometry: {geometry} -->\nanswer\n<!-- id: card-{token} -->\n",
            alix::diagram::fingerprint(source),
        ),
    );
    let owned = ws.join(format!("assets/deck-{token}"));
    std::fs::create_dir_all(&owned).unwrap();
    std::fs::write(owned.join(&png), b"corrupt-png").unwrap();
    std::fs::write(owned.join(&geometry), &geometry_bytes).unwrap();

    let out = alix_for(ws, &["doctor", ws.to_str().unwrap()]);

    assert!(
        !out.status.success(),
        "doctor accepted bytes that do not match the stamped content address:\n{}",
        stderr(&out)
    );
    assert!(
        stderr(&out).contains("does not match its content address"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn doctor_repair_diagrams_deletes_only_the_orphan_and_normalizes_line_endings() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    let decks = ws.join("decks");
    std::fs::create_dir(&decks).unwrap();
    let token = "00000000000000000000000000";
    let png = alix::assets::object_name(b"png", "png");
    let geometry = alix::assets::object_name(b"geometry", "json");
    let stamp = format!(
        "<!-- diagram: fingerprint: {} asset: {png} geometry: {geometry} -->",
        alix::diagram::fingerprint("gone")
    );
    let before = format!(
        "---\r\nformat-version: 1\r\nid: \"deck-{token}\"\r\n---\r\n## q\r\nanswer\r\n{stamp}\r\n<!-- id: card-{token} -->\r\n"
    );
    let deck = decks.join("crlf.md");
    std::fs::write(&deck, &before).unwrap();

    let out = alix(&["doctor", "--repair-diagrams", deck.to_str().unwrap()]);

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let expected = before
        .replace(&format!("{stamp}\r\n"), "")
        .replace("\r\n", "\n");
    assert_eq!(
        expected.as_bytes(),
        std::fs::read(&deck).unwrap(),
        "repair must delete exactly the orphan line and write canonical LF bytes"
    );
}

#[test]
fn doctor_repair_diagrams_refuses_to_modify_a_standalone_deck() {
    let dir = TempDir::new().unwrap();
    let token = "00000000000000000000000000";
    let png = alix::assets::object_name(b"png", "png");
    let geometry = alix::assets::object_name(b"geometry", "json");
    let before = format!(
        "---\nformat-version: 1\nid: \"deck-{token}\"\n---\n## q\nanswer\n<!-- diagram: fingerprint: {} asset: {png} geometry: {geometry} -->\n<!-- id: card-{token} -->\n",
        alix::diagram::fingerprint("gone")
    );
    let deck = dir.path().join("standalone.md");
    std::fs::write(&deck, &before).unwrap();

    let out = alix(&["doctor", "--repair-diagrams", deck.to_str().unwrap()]);

    assert_eq!(
        before,
        std::fs::read_to_string(&deck).unwrap(),
        "refusing an unsupported repair must leave the standalone deck untouched"
    );
    assert!(
        !out.status.success(),
        "the workspace-only repair unexpectedly accepted a standalone deck"
    );
}

#[test]
fn doctor_reports_an_unnormalized_deck_and_normalize_rewrites_it() {
    let dir = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "drift.md",
        "\u{feff}---\r\nid: \"deck-driftdeck\"\r\n---\r\n## q\r\nanswer \r\nhard  \r\n<!-- id: card-drift1 -->\r\n",
    );

    let out = alix(&["doctor", &deck]);
    assert!(
        stderr(&out).contains("not in canonical bytes"),
        "detection: doctor must report the drift, stderr: {}",
        stderr(&out)
    );

    let out = alix(&["doctor", "--normalize", &deck]);
    assert!(out.status.success(), "repair stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("normalized"),
        "repair: doctor must say what it rewrote, stdout: {}",
        stdout(&out)
    );

    let bytes = std::fs::read_to_string(&deck).unwrap();
    assert_eq!(
        "---\nid: \"deck-driftdeck\"\n---\n## q\nanswer\nhard  \n<!-- id: card-drift1 -->\n", bytes,
        "canonical bytes: BOM and CRLF gone, `answer ` trimmed, the hard break kept"
    );

    let out = alix(&["doctor", &deck]);
    assert!(
        !stderr(&out).contains("not in canonical bytes"),
        "idempotence: a normalized deck must stop being reported, stderr: {}",
        stderr(&out)
    );
}

#[test]
fn doctor_repair_comment_order_moves_the_id_last_and_is_idempotent() {
    let dir = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "trailing.md",
        "---\nid: \"deck-mathdeck\"\n---\n## What is 2 + 2?\n4\n<!-- id: card-math1 -->\n<!-- reveal: line -->\n",
    );

    let out = alix(&["doctor", "--repair-comment-order", &deck]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("reordered comment machinery"),
        "stdout: {}",
        stdout(&out)
    );
    let repaired = std::fs::read_to_string(&deck).unwrap();
    assert!(
        repaired.ends_with("4\n<!-- reveal: line -->\n<!-- id: card-math1 -->\n"),
        "{repaired}"
    );

    let out = alix(&["doctor", "--repair-comment-order", &deck]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        !stdout(&out).contains("reordered"),
        "a second run is already canonical: {}",
        stdout(&out)
    );
}

#[test]
fn doctor_repair_comment_order_preserves_private_file_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "private.md",
        "---\nid: \"deck-private\"\n---\n## Private fact\nanswer\n<!-- id: card-private -->\n<!-- reveal: line -->\n",
    );
    std::fs::set_permissions(&deck, std::fs::Permissions::from_mode(0o600)).unwrap();
    let home = TempDir::new().unwrap();
    let out = Command::new("/bin/sh")
        .args([
            "-c",
            "umask 022; exec \"$ALIX_UNDER_TEST\" doctor --repair-comment-order \"$DECK_UNDER_TEST\"",
        ])
        .env("ALIX_UNDER_TEST", env!("CARGO_BIN_EXE_alix"))
        .env("DECK_UNDER_TEST", &deck)
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path())
        .env("XDG_DATA_HOME", home.path())
        .env("XDG_STATE_HOME", home.path())
        .output()
        .expect("failed to run the alix binary");

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let mode = std::fs::metadata(&deck).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        0o600, mode,
        "an opt-in formatting repair must not make a private deck readable by other users"
    );
}

#[test]
fn doctor_repair_comment_order_repairs_through_a_symlink_without_replacing_it() {
    let dir = TempDir::new().unwrap();
    let target = write(
        dir.path(),
        "target.md",
        "---\nid: \"deck-linked\"\n---\n## Linked fact\nanswer\n<!-- id: card-linked -->\n<!-- reveal: line -->\n",
    );
    let link = dir.path().join("linked.md");
    std::os::unix::fs::symlink(&target, &link).unwrap();

    let out = alix(&["doctor", "--repair-comment-order", link.to_str().unwrap()]);

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink(),
        "repairing a symlinked deck must preserve the link instead of replacing it with a divergent copy"
    );
    assert!(
        std::fs::read_to_string(&target)
            .unwrap()
            .ends_with("answer\n<!-- reveal: line -->\n<!-- id: card-linked -->\n"),
        "the repair must reach the linked deck"
    );
}

#[test]
fn doctor_repair_frontmatter_order_moves_machine_lines_last() {
    let dir = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "scrambled.md",
        "---\nid: \"deck-mathdeck\"\ntitle: Scrambled\n---\n## What is 2 + 2?\n4\n<!-- id: card-math1 -->\n",
    );

    let out = alix(&["doctor", "--repair-frontmatter-order", &deck]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("reordered frontmatter"),
        "stdout: {}",
        stdout(&out)
    );
    let repaired = std::fs::read_to_string(&deck).unwrap();
    assert!(
        repaired.starts_with("---\ntitle: Scrambled\nid: \"deck-mathdeck\"\n---\n"),
        "{repaired}"
    );

    let out = alix(&["doctor", "--repair-frontmatter-order", &deck]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        !stdout(&out).contains("reordered"),
        "a second run is already canonical: {}",
        stdout(&out)
    );
}

/// A repair is offered by the check that found the problem, so the two must
/// walk the same files: a draft that has not been initialized yet is ordinary
/// input the check already diagnoses.
#[test]
fn doctor_repairs_the_uninitialized_nested_deck_it_diagnoses() {
    let root = TempDir::new().unwrap();
    let workspace = root.path().join("nested");
    let decks = workspace.join("decks");
    std::fs::create_dir_all(&decks).unwrap();
    std::fs::write(workspace.join("alix.toml"), "title = \"Nested\"\n").unwrap();
    let deck = decks.join("draft.md");
    std::fs::write(
        &deck,
        "## q\ntarget and target\n<!-- blank: span hidden=\"target\" occurrence=2 b:a1b2c3 position:1 -->\n",
    )
    .unwrap();

    let check = alix_for(root.path(), &["doctor", root.path().to_str().unwrap()]);
    assert!(
        stderr(&check).contains("--repair-positions"),
        "the check must diagnose this exact deck first: {}",
        stderr(&check)
    );

    let repair = alix_for(
        root.path(),
        &[
            "doctor",
            root.path().to_str().unwrap(),
            "--repair-positions",
        ],
    );
    assert!(repair.status.success(), "stderr: {}", stderr(&repair));
    let text = std::fs::read_to_string(&deck).unwrap();
    assert!(
        text.contains("occurrence=2 b:a1b2c3 position:12 -->"),
        "the offered repair silently skipped the diagnosed deck: {text}"
    );
}

/// `is_dir` follows directory symlinks, so an alias pointing back into the tree
/// reaches one physical workspace over and over until the kernel gives up.
#[cfg(unix)]
#[test]
fn doctor_reports_a_symlinked_workspace_cycle_only_once() {
    let root = TempDir::new().unwrap();
    let workspace = root.path().join("nested");
    let decks = workspace.join("decks");
    std::fs::create_dir_all(&decks).unwrap();
    std::fs::write(workspace.join("alix.toml"), "title = \"Nested\"\n").unwrap();
    std::fs::write(
        decks.join("cards.md"),
        "## q\ntarget and target\n<!-- blank: span hidden=\"target\" occurrence=2 b:a1b2c3 position:1 -->\n",
    )
    .unwrap();
    std::os::unix::fs::symlink(&workspace, workspace.join("loop")).unwrap();

    let out = alix_for(root.path(), &["doctor", root.path().to_str().unwrap()]);
    let occurrences = stderr(&out).matches("--repair-positions").count();
    assert_eq!(
        1, occurrences,
        "one physical finding must not be repeated through a directory cycle"
    );
}

#[cfg(unix)]
#[test]
fn doctor_does_not_report_an_unreadable_profile_root_as_empty_and_healthy() {
    use std::os::unix::fs::PermissionsExt;

    let root = TempDir::new().unwrap();
    std::fs::write(root.path().join("cards.md"), VALID_DECK).unwrap();
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o000)).unwrap();
    let out = alix(&["doctor", root.path().to_str().unwrap()]);
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();

    let text = format!("{}{}", stdout(&out), stderr(&out));
    assert!(
        !out.status.success() || text.contains("permission") || text.contains("cannot read"),
        "doctor must diagnose the unreadable target instead of calling it empty and healthy: {text}"
    );
}

#[cfg(unix)]
#[test]
fn doctor_names_a_deck_folder_it_cannot_read() {
    use std::os::unix::fs::PermissionsExt;

    let root = TempDir::new().unwrap();
    std::fs::write(root.path().join("cards.md"), VALID_DECK).unwrap();
    let locked = root.path().join("locked");
    std::fs::create_dir(&locked).unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    let out = alix_for(root.path(), &["doctor", root.path().to_str().unwrap()]);
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700)).unwrap();

    let text = format!("{}{}", stdout(&out), stderr(&out));
    assert!(
        text.contains("cannot read") && text.contains("locked"),
        "a folder alix could not read is named rather than counted as zero decks: {text}"
    );
}

#[cfg(unix)]
#[test]
fn doctor_does_not_call_an_unreadable_deck_file_empty_and_healthy() {
    use std::os::unix::fs::PermissionsExt;

    let root = TempDir::new().unwrap();
    let deck = root.path().join("cards.md");
    std::fs::write(&deck, VALID_DECK).unwrap();
    std::fs::set_permissions(&deck, std::fs::Permissions::from_mode(0o000)).unwrap();
    let out = alix(&["doctor", root.path().to_str().unwrap()]);
    std::fs::set_permissions(&deck, std::fs::Permissions::from_mode(0o600)).unwrap();

    let text = format!("{}{}", stdout(&out), stderr(&out));
    assert!(
        !out.status.success()
            || (text.contains("cards.md")
                && (text.contains("cannot read") || text.contains("permission"))),
        "doctor must name the unreadable deck instead of issuing a successful zero-deck bill of health: {text}"
    );
}

#[test]
fn stats_and_list_report_ignored_cards_beside_the_live_ones() {
    let dir = TempDir::new().unwrap();
    let deck = write(
        dir.path(),
        "drafts.md",
        "---\nformat-version: 1\nid: \"deck-draftdeck\"\n---\n## live\na\n<!-- id: card-live1 -->\n## draft\nb\n<!-- ignore -->\n<!-- id: card-draft1 -->\n",
    );
    let stats = alix_for(dir.path(), &["stats", &deck]);
    assert!(stats.status.success(), "stderr: {}", stderr(&stats));
    assert!(
        stdout(&stats).contains("(1 cards, 1 ignored)"),
        "stdout: {}",
        stdout(&stats)
    );
    let list = alix_for(dir.path(), &["list", &deck]);
    assert!(list.status.success(), "stderr: {}", stderr(&list));
    assert!(
        stdout(&list).contains("[ignored] draft"),
        "stdout: {}",
        stdout(&list)
    );
}

fn test_data_dir(home: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        home.join("Library/Application Support/alix")
    }
    #[cfg(not(target_os = "macos"))]
    {
        home.join("alix")
    }
}

fn test_token_file(home: &Path, profile: &str) -> PathBuf {
    test_data_dir(home).join("tokens").join(profile)
}

fn write_token_file(home: &Path, profile: &str, content_token: &str) {
    let path = test_token_file(home, profile);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, format!("token = \"{content_token}\"\n")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
}

#[test]
fn profile_add_writes_no_token_line() {
    let home = TempDir::new().unwrap();
    add_profile(home.path(), "main", &home.path().join("decks"));

    let profile =
        std::fs::read_to_string(test_config_dir(home.path()).join("profiles/main.toml")).unwrap();

    assert!(
        !profile
            .lines()
            .any(|line| line.trim_start().starts_with("token")),
        "{profile}"
    );
    assert!(!test_token_file(home.path(), "main").exists());
}

#[test]
fn a_profile_file_with_a_token_line_is_an_unknown_key() {
    let home = TempDir::new().unwrap();
    let decks = home.path().join("decks");
    std::fs::create_dir(&decks).unwrap();
    install_profile_fixture(
        home.path(),
        "main",
        &decks,
        "[serve]\ntoken = \"0123456789abcdef0123456789abcdef\"\n",
    );

    let out = raw_alix_env(&["config"], home.path(), &[]);

    assert!(!out.status.success(), "{}", stdout(&out));
    assert!(
        stderr(&out).contains("unknown field `token`"),
        "{}",
        stderr(&out)
    );
}

#[cfg(unix)]
#[test]
fn a_token_file_that_does_not_read_fails_the_bug_report_naming_it() {
    let home = TempDir::new().unwrap();
    let decks = home.path().join("decks");
    let reports = home.path().join("reports");
    std::fs::create_dir_all(&decks).unwrap();
    add_profile(home.path(), "main", &decks);
    add_profile(home.path(), "other", &home.path().join("other-decks"));
    write_token_file(home.path(), "main", "0123456789abcdef0123456789abcdef");
    let broken = test_token_file(home.path(), "other");
    std::fs::write(&broken, "not a token\n").unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&broken, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    let out = raw_alix_env(
        &["bug-report", "--out", reports.to_str().unwrap()],
        home.path(),
        &[],
    );

    assert!(!out.status.success(), "{}", stdout(&out));
    assert!(
        stderr(&out).contains(broken.to_str().unwrap()),
        "{}",
        stderr(&out)
    );
    assert!(!reports.exists() || std::fs::read_dir(&reports).unwrap().next().is_none());
}

fn local_profile_command(home: &Path, profile: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_alix"));
    command
        .args(["--port", "0", "--local", "profile", profile])
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home)
        .env("XDG_DATA_HOME", home)
        .env("XDG_STATE_HOME", home)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    command
}

fn start_local_profile(home: &Path, profile: &str) -> (RunningServer, Served) {
    let mut child = RunningServer(
        local_profile_command(home, profile)
            .spawn()
            .expect("failed to spawn the alix server"),
    );
    let served = take_server_port(&mut child);
    (child, served)
}

/// Fails the test instead of hanging when the server starts after all.
fn start_expecting_failure(mut command: Command) -> (String, String) {
    use std::io::{BufRead, Read};

    let mut child = RunningServer(command.spawn().expect("failed to spawn the alix server"));
    let mut printed = String::new();
    for line in std::io::BufReader::new(child.stdout.take().expect("stdout was piped")).lines() {
        let line = line.unwrap();
        assert!(
            !line.contains("http://127.0.0.1:"),
            "the server started: {line}"
        );
        printed.push_str(&line);
        printed.push('\n');
    }
    let mut errors = String::new();
    child
        .stderr
        .take()
        .expect("stderr was piped")
        .read_to_string(&mut errors)
        .unwrap();
    assert!(!child.wait().unwrap().success(), "{printed}{errors}");
    (printed, errors)
}

fn version_status(port: u16, token: Option<&str>, path: &str) -> String {
    let response = server_request_with(port, token, "GET", path, "");
    String::from_utf8_lossy(&response[..12.min(response.len())]).to_string()
}

#[cfg(unix)]
#[test]
fn a_first_start_mints_the_token_file_owner_only() {
    use std::os::unix::fs::PermissionsExt;

    let home = TempDir::new().unwrap();
    let decks = home.path().join("decks");
    std::fs::create_dir(&decks).unwrap();
    write(&decks, "d.md", VALID_DECK);
    add_profile(home.path(), "main", &decks);
    let token_file = test_token_file(home.path(), "main");
    assert!(!token_file.exists(), "profile add minted a token file");

    let (_server, served) = start_local_profile(home.path(), "main");

    let mode = std::fs::metadata(&token_file).unwrap().permissions().mode();
    assert_eq!(0o600, mode & 0o777, "token file mode {mode:o}");
    assert_eq!(
        format!("token = \"{}\"\n", served.token),
        std::fs::read_to_string(&token_file).unwrap(),
        "the printed token is the one in the file"
    );
    let wrong = "0".repeat(32);
    let rows = [
        (
            "the printed bearer token",
            Some(served.token.as_str()),
            "/api/version".to_string(),
            "HTTP/1.1 200",
        ),
        ("no token", None, "/api/version".to_string(), "HTTP/1.1 401"),
        (
            "a wrong bearer token",
            Some(wrong.as_str()),
            "/api/version".to_string(),
            "HTTP/1.1 401",
        ),
        (
            "the printed token only as a query",
            None,
            format!("/api/version?token={}", served.token),
            "HTTP/1.1 401",
        ),
    ];
    for (label, token, path, expected) in rows {
        assert_eq!(
            expected,
            version_status(served.port, token, &path),
            "{label}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_second_start_reuses_the_token() {
    let home = TempDir::new().unwrap();
    let decks = home.path().join("decks");
    std::fs::create_dir(&decks).unwrap();
    add_profile(home.path(), "main", &decks);

    let (first_server, first) = start_local_profile(home.path(), "main");
    let minted = std::fs::read(test_token_file(home.path(), "main")).unwrap();
    drop(first_server);
    let (_second_server, second) = start_local_profile(home.path(), "main");

    assert!(first.token == second.token, "a restart changed the token");
    assert_eq!(
        minted,
        std::fs::read(test_token_file(home.path(), "main")).unwrap(),
        "a restart rewrote the token file"
    );
    assert_eq!(
        "HTTP/1.1 200",
        version_status(second.port, Some(&first.token), "/api/version")
    );
}

#[cfg(unix)]
#[test]
fn deleting_the_token_file_mints_a_new_one() {
    let home = TempDir::new().unwrap();
    let decks = home.path().join("decks");
    std::fs::create_dir(&decks).unwrap();
    add_profile(home.path(), "main", &decks);

    let (first_server, first) = start_local_profile(home.path(), "main");
    drop(first_server);
    std::fs::remove_file(test_token_file(home.path(), "main")).unwrap();
    let (_second_server, second) = start_local_profile(home.path(), "main");

    assert!(first.token != second.token, "the deleted token came back");
    assert_eq!(
        "HTTP/1.1 401",
        version_status(second.port, Some(&first.token), "/api/version"),
        "the replaced token still opens the API"
    );
    assert_eq!(
        "HTTP/1.1 200",
        version_status(second.port, Some(&second.token), "/api/version")
    );
}

#[cfg(unix)]
#[test]
fn a_token_file_with_wrong_content_or_mode_fails_the_start() {
    use std::os::unix::fs::PermissionsExt;

    let valid = "0123456789abcdef0123456789abcdef";
    let failing: [(&str, String, u32, &str); 7] = [
        ("an empty file", String::new(), 0o600, ""),
        ("text that is not TOML", format!("{valid}\n"), 0o600, valid),
        (
            "an unknown key",
            format!("token = \"{valid}\"\nversion = 1\n"),
            0o600,
            valid,
        ),
        (
            "uppercase hex",
            format!("token = \"{}\"\n", valid.to_uppercase()),
            0o600,
            "0123456789ABCDEF",
        ),
        (
            "31 characters",
            format!("token = \"{}\"\n", &valid[1..]),
            0o600,
            &valid[1..],
        ),
        (
            "a mode readable by others",
            format!("token = \"{valid}\"\n"),
            0o644,
            valid,
        ),
        (
            "a mode writable by the group",
            format!("token = \"{valid}\"\n"),
            0o620,
            valid,
        ),
    ];
    for (label, content, mode, secret) in failing {
        let home = TempDir::new().unwrap();
        let decks = home.path().join("decks");
        std::fs::create_dir(&decks).unwrap();
        add_profile(home.path(), "main", &decks);
        let token_file = test_token_file(home.path(), "main");
        std::fs::create_dir_all(token_file.parent().unwrap()).unwrap();
        std::fs::write(&token_file, &content).unwrap();
        std::fs::set_permissions(&token_file, std::fs::Permissions::from_mode(mode)).unwrap();

        let (printed, errors) = start_expecting_failure(local_profile_command(home.path(), "main"));

        assert!(
            errors.contains(token_file.to_str().unwrap()),
            "{label}: the error does not name the token file: {errors}"
        );
        assert!(
            secret.is_empty() || !(printed.contains(secret) || errors.contains(secret)),
            "{label}: a failed start printed the file's value"
        );
        assert_eq!(
            content,
            std::fs::read_to_string(&token_file).unwrap(),
            "{label}: the failed start changed the token file"
        );
    }

    let passing = [
        ("the written line", format!("token = \"{valid}\"\n"), 0o600),
        ("a read-only file", format!("token = \"{valid}\"\n"), 0o400),
        (
            "a comment and a blank line",
            format!("# main profile\n\ntoken = \"{valid}\"\n"),
            0o600,
        ),
    ];
    for (label, content, mode) in passing {
        let home = TempDir::new().unwrap();
        let decks = home.path().join("decks");
        std::fs::create_dir(&decks).unwrap();
        add_profile(home.path(), "main", &decks);
        let token_file = test_token_file(home.path(), "main");
        std::fs::create_dir_all(token_file.parent().unwrap()).unwrap();
        std::fs::write(&token_file, &content).unwrap();
        std::fs::set_permissions(&token_file, std::fs::Permissions::from_mode(mode)).unwrap();

        let (_server, served) = start_local_profile(home.path(), "main");

        assert!(
            served.token == valid,
            "{label}: the file's token was not used"
        );
        assert_eq!(
            content,
            std::fs::read_to_string(&token_file).unwrap(),
            "{label}: the start rewrote the token file"
        );
    }
}

#[test]
fn a_start_that_cannot_bind_mints_no_token_file() {
    let home = TempDir::new().unwrap();
    let decks = home.path().join("decks");
    std::fs::create_dir(&decks).unwrap();
    add_profile(home.path(), "main", &decks);
    let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = taken.local_addr().unwrap().port().to_string();
    let mut command = Command::new(env!("CARGO_BIN_EXE_alix"));
    command
        .args(["--port", &port, "--local", "profile", "main"])
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path())
        .env("XDG_DATA_HOME", home.path())
        .env("XDG_STATE_HOME", home.path())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());

    start_expecting_failure(command);

    assert!(!test_token_file(home.path(), "main").exists());
}

#[cfg(unix)]
#[test]
fn rename_moves_the_token_file_and_the_token_still_works() {
    let home = TempDir::new().unwrap();
    let decks = home.path().join("decks");
    std::fs::create_dir(&decks).unwrap();
    add_profile(home.path(), "main", &decks);
    let (first_server, first) = start_local_profile(home.path(), "main");
    drop(first_server);

    let renamed = raw_alix_env(&["profile", "rename", "main", "study"], home.path(), &[]);
    assert!(renamed.status.success(), "{}", stderr(&renamed));
    assert!(!test_token_file(home.path(), "main").exists());
    let (_server, served) = start_local_profile(home.path(), "study");

    assert!(
        first.token == served.token,
        "the renamed profile has a new token"
    );
    assert_eq!(
        "HTTP/1.1 200",
        version_status(served.port, Some(&first.token), "/api/version")
    );
}

#[cfg(unix)]
#[test]
fn remove_deletes_the_token_file() {
    let home = TempDir::new().unwrap();
    let decks = home.path().join("decks");
    std::fs::create_dir(&decks).unwrap();
    add_profile(home.path(), "main", &decks);
    let (server, _served) = start_local_profile(home.path(), "main");
    drop(server);
    assert!(test_token_file(home.path(), "main").exists());

    let unconfirmed = raw_alix_env(&["profile", "remove", "main"], home.path(), &[]);
    assert!(!unconfirmed.status.success());
    assert!(
        stderr(&unconfirmed).contains("its tutorial progress and its token file"),
        "{}",
        stderr(&unconfirmed)
    );
    assert!(test_token_file(home.path(), "main").exists());

    let removed = raw_alix_env(&["profile", "remove", "main", "--yes"], home.path(), &[]);

    assert!(removed.status.success(), "{}", stderr(&removed));
    assert!(!test_token_file(home.path(), "main").exists());
    assert!(decks.exists());
}

#[cfg(unix)]
#[test]
fn two_starts_of_one_profile_end_with_one_token_both_accept() {
    let home = TempDir::new().unwrap();
    let decks = home.path().join("decks");
    std::fs::create_dir(&decks).unwrap();
    add_profile(home.path(), "main", &decks);

    let (_first_server, first) = start_local_profile(home.path(), "main");
    let (_second_server, second) = start_local_profile(home.path(), "main");

    assert!(first.token == second.token, "two starts minted two tokens");
    for (label, port) in [("first", first.port), ("second", second.port)] {
        assert_eq!(
            "HTTP/1.1 200",
            version_status(port, Some(&first.token), "/api/version"),
            "{label} server"
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn the_first_run_profile_gets_its_token_at_its_first_start() {
    use std::{io::Write, os::unix::fs::PermissionsExt, process::Stdio};

    let home = TempDir::new().unwrap();
    let runner = home.path().join("first-run.sh");
    std::fs::write(
        &runner,
        "#!/bin/sh\nexec \"$ALIX_BIN\" config > /dev/null\n",
    )
    .unwrap();
    std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut child = Command::new("script")
        .args(["-q", "-e", "-c", "\"$ALIX_RUNNER\"", "/dev/null"])
        .env("ALIX_RUNNER", &runner)
        .env("ALIX_BIN", env!("CARGO_BIN_EXE_alix"))
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path())
        .env("XDG_DATA_HOME", home.path())
        .env("XDG_STATE_HOME", home.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(child.stdin.take().unwrap()).unwrap();
    let created = child.wait_with_output().unwrap();
    assert!(
        stdout(&created).contains("created profile `main`"),
        "{}",
        stdout(&created)
    );
    let token_file = test_token_file(home.path(), "main");
    assert!(
        !token_file.exists(),
        "the first-run question minted a token"
    );

    let (_server, served) = start_local_profile(home.path(), "main");

    assert_eq!(
        format!("token = \"{}\"\n", served.token),
        std::fs::read_to_string(&token_file).unwrap()
    );
    assert_eq!(
        "HTTP/1.1 200",
        version_status(served.port, Some(&served.token), "/api/version")
    );
}

#[test]
fn a_sync_identity_write_failure_precedes_the_success_banner() {
    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    let decks = dir.path().join("decks");
    std::fs::create_dir(&decks).unwrap();
    std::fs::write(decks.join(".alix"), "not a directory\n").unwrap();
    install_profile_fixture(home.path(), "main", &decks, "");

    let out = raw_alix_env(
        &["--port", "0", "--local", "profile", "main"],
        home.path(),
        &[],
    );
    let out_stdout = stdout(&out);
    let out_stderr = stderr(&out);

    assert!(
        !out.status.success(),
        "the identity failure must stop startup"
    );
    assert!(
        !out_stdout.contains("Serving "),
        "startup must not announce success before recording the root identity: {out_stdout}"
    );
    assert!(
        out_stderr.contains("cannot record the served folder's sync identity")
            && out_stderr.contains(".alix")
            && out_stderr.contains("the folder must be writable"),
        "the error names the policy and location: {out_stderr}"
    );
}

#[test]
fn a_decks_root_without_a_readable_sync_identity_fails_the_launch() {
    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    let decks = dir.path().join("decks");
    std::fs::create_dir_all(decks.join(".alix")).unwrap();
    std::fs::write(decks.join(".alix/sync.toml"), "root_id = \"bad\"\n").unwrap();
    install_profile_fixture(home.path(), "main", &decks, "");

    let out = raw_alix_env(
        &["--port", "0", "--local", "profile", "main"],
        home.path(),
        &[],
    );
    let out_stdout = stdout(&out);
    let out_stderr = stderr(&out);

    assert!(
        !out.status.success(),
        "the damaged identity must stop startup"
    );
    assert!(!out_stdout.contains("Serving "), "{out_stdout}");
    assert!(
        out_stderr.contains("cannot record the served folder's sync identity")
            && out_stderr.contains("sync.toml"),
        "{out_stderr}"
    );
}

#[test]
fn doctor_on_a_workspace_reports_a_deck_root_nested_in_a_manifest_root_as_an_error() {
    let root = TempDir::new().unwrap();
    let workspace = root.path();
    std::fs::create_dir_all(workspace.join("decks")).unwrap();
    std::fs::create_dir_all(workspace.join("crates/core/inner")).unwrap();
    std::fs::write(
        workspace.join("alix.toml"),
        "[cite]\ncode = \"crates/core\"\n\n[defaults]\ncolour = \"red\"\n",
    )
    .unwrap();
    std::fs::write(
        workspace.join("decks/cards.md"),
        "---\nformat-version: 1\nid: \"deck-mathdeck\"\ncite:\n  - inner: crates/core/inner\n---\n## What is 2 + 2?\n4\n<!-- id: card-math1 -->\n",
    )
    .unwrap();

    let out = alix_for(workspace, &["doctor", workspace.to_str().unwrap()]);
    let text = stderr(&out);
    assert!(
        !out.status.success(),
        "step exit: a nested root fails doctor: {text}"
    );
    assert!(
        text.lines().any(|line| line.starts_with("error: ")
            && line.contains("cards.md")
            && line.contains("`code`")
            && line.contains("`inner`")
            && line.contains("nest")),
        "step nesting: an error line names the deck and both keys: {text}"
    );
    assert!(
        text.lines()
            .any(|line| line.starts_with("warning: ") && line.contains("`colour`")),
        "step defaults: an unknown `[defaults]` key warns: {text}"
    );
}

const SOURCE_DECK: &str = "---\nid: \"deck-sourced\"\n---\n# Alpha\n<!-- id: topic-alpha -->\n\n## \
                           q1\na1\n\n# Beta\n<!-- id: topic-beta -->\n\n## q2\na2\n";

fn source_workspace() -> TempDir {
    let root = TempDir::new().unwrap();
    std::fs::write(root.path().join("alix.toml"), "").unwrap();
    std::fs::create_dir_all(root.path().join("decks")).unwrap();
    std::fs::create_dir_all(root.path().join("live")).unwrap();
    write(&root.path().join("decks"), "d.md", SOURCE_DECK);
    write(&root.path().join("live"), "a.rs", "fn main() {}\n");
    root
}

#[test]
fn deck_source_add_list_bind_unbind_remove_round_trip_by_id_prefix() {
    let root = source_workspace();
    let home = TempDir::new().unwrap();
    add_profile_owning(home.path(), "main", root.path());
    let run = |args: &[&str]| alix_in(root.path(), home.path(), args);
    let live = root.path().join("live");
    let id = alix::sources::source_id(b"fn main() {}\n");
    let copy = root
        .path()
        .join("sources")
        .join("deck-sourced")
        .join(format!("{id}.rs"));

    let root_arg = format!("sdk={}", live.display());
    let out = run(&[
        "deck",
        "source",
        "add",
        "decks/d.md",
        "live/a.rs",
        "--root",
        &root_arg,
        "--topic",
        "topic-al",
    ]);
    assert!(out.status.success(), "add: {}", stderr(&out));
    assert!(
        stdout(&out).contains(&format!("added {id} sdk:a.rs")),
        "add: {}",
        stdout(&out)
    );
    assert!(copy.is_file(), "add: the copy is written");

    let out = run(&[
        "deck",
        "source",
        "bind",
        "deck-sou",
        &id[..12],
        "1|topic-be",
    ]);
    assert!(out.status.success(), "bind: {}", stderr(&out));

    let out = run(&["deck", "source", "list", "deck-sourced"]);
    assert!(out.status.success(), "list: {}", stderr(&out));
    let listing = stdout(&out);
    for expected in [
        id.as_str(),
        "13 bytes",
        "sdk:a.rs",
        "same",
        "topic-alpha, 1|topic-beta",
        "Alpha",
    ] {
        assert!(
            listing.contains(expected),
            "list: no {expected:?} in {listing}"
        );
    }

    let out = run(&["deck", "source", "root", "unset", "deck-sourced", "sdk"]);
    assert!(out.status.success(), "root unset: {}", stderr(&out));
    assert!(
        stdout(&out).contains("-> (none)"),
        "root unset: {}",
        stdout(&out)
    );
    let listing = stdout(&run(&["deck", "source", "list", "deck-sourced"]));
    assert!(
        listing.contains("unchecked"),
        "list without a root: {listing}"
    );

    let out = run(&[
        "deck",
        "source",
        "unbind",
        "deck-sourced",
        &id[..12],
        "topic-be",
    ]);
    assert!(out.status.success(), "unbind: {}", stderr(&out));
    let listing = stdout(&run(&["deck", "source", "list", "deck-sourced"]));
    assert!(
        listing.contains("bound to topic-alpha\n"),
        "unbind: beta is gone: {listing}"
    );

    let out = run(&["deck", "source", "remove", "deck-sourced", &id[..12]]);
    assert!(out.status.success(), "remove: {}", stderr(&out));
    assert!(
        stdout(&out).contains(&format!("removed {id} sdk:a.rs")),
        "remove: {}",
        stdout(&out)
    );
    assert!(!copy.exists(), "remove: the copy is deleted");
}

#[test]
fn deck_source_add_warns_on_a_topic_over_a_backends_limit_and_list_and_doctor_show_it() {
    let root = source_workspace();
    let home = TempDir::new().unwrap();
    add_profile_owning(home.path(), "main", root.path());
    let run = |args: &[&str]| alix_in(root.path(), home.path(), args);
    write(
        &root.path().join("live"),
        "big.txt",
        &format!("{}\n", "x".repeat(329_999)),
    );
    let root_arg = format!("sdk={}", root.path().join("live").display());

    let out = run(&[
        "deck",
        "source",
        "add",
        "decks/d.md",
        "live/big.txt",
        "--root",
        &root_arg,
        "--topic",
        "topic-al",
    ]);
    assert!(
        out.status.success(),
        "add: an oversized topic is never refused: {}",
        stderr(&out)
    );
    let warnings = stderr(&out);
    assert!(
        warnings.lines().any(|line| {
            line.starts_with("warning: topic `Alpha` exceeds copilot's limit: ")
                && line.ends_with(" of 128000 estimated tokens")
        }),
        "add: warns for the 128,000-token backend: {warnings}"
    );
    assert!(
        !warnings.contains("claude's limit"),
        "add: 330 KB is under claude's limit: {warnings}"
    );

    let listing = stdout(&run(&["deck", "source", "list", "deck-sourced"]));
    assert!(
        listing.lines().any(|line| {
            line.trim_start().starts_with("copilot")
                && line.ends_with("of 128000 estimated tokens  exceeds the limit")
        }),
        "list: copilot's reading is marked: {listing}"
    );
    assert!(
        listing.lines().any(|line| {
            line.trim_start().starts_with("codex")
                && line.contains(" of 1048576 characters")
                && !line.contains("exceeds")
        }),
        "list: codex's reading is within its limit: {listing}"
    );

    let report = stderr(&run(&["doctor", "decks/d.md"]));
    assert!(
        report.lines().any(|line| line.starts_with("warning: ")
            && line.contains("topic `Alpha` exceeds copilot's limit: ")),
        "doctor: the same warning: {report}"
    );
}

#[test]
fn doctor_without_a_path_measures_topics_with_the_global_exam_extra_like_the_path_route() {
    let root = source_workspace();
    let home = TempDir::new().unwrap();
    add_profile_owning(home.path(), "main", root.path());
    let run = |args: &[&str]| alix_in(root.path(), home.path(), args);
    let root_arg = format!("sdk={}", root.path().join("live").display());
    let out = run(&[
        "deck",
        "source",
        "add",
        "decks/d.md",
        "live/a.rs",
        "--root",
        &root_arg,
        "--topic",
        "topic-al",
    ]);
    assert!(out.status.success(), "add: {}", stderr(&out));
    std::fs::write(
        test_config_dir(home.path()).join("config.toml"),
        format!("[exam]\nextra = \"{}\"\n", "x".repeat(330_000)),
    )
    .unwrap();
    let warning_of = |report: &str| {
        report
            .lines()
            .filter(|line| line.starts_with("warning: "))
            .find_map(|line| {
                line.find("topic `Alpha` exceeds copilot's limit: ")
                    .map(|at| line[at..].to_string())
            })
    };

    let by_path = stderr(&run(&["doctor", "decks/d.md"]));
    let expected = warning_of(&by_path);
    assert!(
        expected
            .as_deref()
            .is_some_and(|line| line.ends_with(" of 128000 estimated tokens")),
        "explicit path: the global extra pushes the topic over copilot's limit: {by_path}"
    );

    let without_path = stderr(&run(&["doctor"]));
    assert_eq!(
        expected,
        warning_of(&without_path),
        "no path: the same warning with the same size: {without_path}"
    );
}

#[test]
fn doctor_repair_sources_refreezes_a_drifted_source_only_when_asked() {
    let root = source_workspace();
    let home = TempDir::new().unwrap();
    add_profile_owning(home.path(), "main", root.path());
    let run = |args: &[&str]| alix_in(root.path(), home.path(), args);
    let ws = root.path().to_str().unwrap();
    let root_arg = format!("sdk={}", root.path().join("live").display());
    let out = run(&[
        "deck",
        "source",
        "add",
        "decks/d.md",
        "live/a.rs",
        "--root",
        &root_arg,
        "--topic",
        "topic-alpha",
    ]);
    assert!(out.status.success(), "add: {}", stderr(&out));
    let folder = root.path().join("sources").join("deck-sourced");
    let old_copy = folder.join(format!(
        "{}.rs",
        alix::sources::source_id(b"fn main() {}\n")
    ));
    let edited = b"fn main() { println!(); }\n";
    let new_id = alix::sources::source_id(edited);
    std::fs::write(root.path().join("live").join("a.rs"), edited).unwrap();
    let drift_line = "source `sdk:a.rs` changed since it was frozen";

    let out = run(&["doctor", ws]);
    assert!(
        out.status.success() && !stderr(&out).contains(drift_line),
        "plain doctor: quiet about drift: {}",
        stderr(&out)
    );
    assert!(old_copy.is_file(), "plain doctor: nothing refrozen");

    let out = run(&["doctor", ws, "--warn-on-source-drift"]);
    assert!(
        out.status.success() && stderr(&out).contains(drift_line),
        "the drift flag: one warning: {}",
        stderr(&out)
    );
    assert!(old_copy.is_file(), "the drift flag: nothing refrozen");

    let profile_file = test_config_dir(home.path()).join("profiles/main.toml");
    let loading = std::fs::read_to_string(&profile_file).unwrap();
    std::fs::write(&profile_file, format!("{loading}\n[ask]\nnonsense = 1\n")).unwrap();
    let out = run(&["doctor", "--repair-sources", "--warn-on-source-drift"]);
    let text = format!("{}{}", stdout(&out), stderr(&out));
    assert!(
        text.lines()
            .any(|line| line.starts_with("! sources  skipped: the profile does not load")),
        "settings that do not load: the source checks are skipped: {text}"
    );
    assert!(
        !text.contains(drift_line) && !text.contains("refroze"),
        "settings that do not load: no source finding and no repair: {text}"
    );
    assert!(
        old_copy.is_file(),
        "settings that do not load: nothing refrozen"
    );
    std::fs::write(&profile_file, loading).unwrap();
    let out = run(&["doctor", "--warn-on-source-drift"]);
    assert!(
        stderr(&out).contains(drift_line),
        "control: bare doctor with loading settings reports the drift: {}{}",
        stdout(&out),
        stderr(&out)
    );

    let out = run(&["doctor", ws, "--repair-sources"]);
    assert!(out.status.success(), "repair: {}", stderr(&out));
    assert!(
        stdout(&out).contains(&format!("refroze sdk:a.rs as {new_id}")),
        "repair: names the new id: {}",
        stdout(&out)
    );
    assert!(
        folder.join(format!("{new_id}.rs")).is_file() && !old_copy.exists(),
        "repair: the new copy replaces the old"
    );
    let out = run(&["doctor", ws, "--warn-on-source-drift"]);
    assert!(
        !stderr(&out).contains(drift_line),
        "after repair: no drift: {}",
        stderr(&out)
    );

    for flag in ["--repair-source-locators", "--warn-on-source-locator-drift"] {
        let out = run(&["doctor", ws, flag]);
        assert!(
            !out.status.success() && stderr(&out).contains(flag),
            "{flag}: an unknown flag: {}",
            stderr(&out)
        );
    }
}

#[test]
fn doctor_keep_results_requires_repair_sources() {
    let root = source_workspace();
    let home = TempDir::new().unwrap();
    add_profile_owning(home.path(), "main", root.path());
    let run = |args: &[&str]| alix_in(root.path(), home.path(), args);
    let ws = root.path().to_str().unwrap();

    let out = run(&["doctor", ws, "--keep-results"]);
    assert!(
        !out.status.success(),
        "--keep-results alone is refused: {}",
        stderr(&out)
    );
    assert!(
        stderr(&out).contains("--repair-sources"),
        "the refusal names --repair-sources: {}",
        stderr(&out)
    );

    let out = run(&["doctor", ws, "--repair-sources", "--keep-results"]);
    assert!(
        out.status.success(),
        "beside --repair-sources it is accepted: {}",
        stderr(&out)
    );
}

#[test]
fn deck_source_add_refuses_a_url_and_points_at_saving_the_page() {
    let root = source_workspace();
    let home = TempDir::new().unwrap();
    add_profile_owning(home.path(), "main", root.path());
    let out = alix_in(
        root.path(),
        home.path(),
        &[
            "deck",
            "source",
            "add",
            "decks/d.md",
            "https://example.com/page.html",
            "--topic",
            "topic-alpha",
        ],
    );
    assert!(!out.status.success(), "a URL is refused");
    assert!(
        stderr(&out).contains("save the page as a file"),
        "{}",
        stderr(&out)
    );
    assert!(!root.path().join("sources").exists(), "nothing was written");
}

#[test]
fn deck_source_commands_resolve_the_deck_by_unique_id_prefix_and_refuse_an_ambiguous_one() {
    let root = source_workspace();
    write(
        &root.path().join("decks"),
        "e.md",
        &SOURCE_DECK.replace("deck-sourced", "deck-sourcer"),
    );
    let home = TempDir::new().unwrap();
    add_profile_owning(home.path(), "main", root.path());

    let out = alix_in(
        root.path(),
        home.path(),
        &["deck", "source", "list", "deck-sourc"],
    );
    assert!(!out.status.success(), "an ambiguous prefix is refused");
    let message = stderr(&out);
    assert!(
        message.contains("`deck-sourc` matches 2 decks")
            && message.contains("deck-sourced")
            && message.contains("deck-sourcer"),
        "{message}"
    );

    let out = alix_in(
        root.path(),
        home.path(),
        &["deck", "source", "list", "deck-sourcer"],
    );
    assert!(!out.status.success(), "a duplicated topic id is refused");
    assert!(
        stderr(&out).contains("topic id `topic-alpha` is also at"),
        "the shared finding is printed: {}",
        stderr(&out)
    );

    std::fs::write(
        root.path().join("decks").join("e.md"),
        "---\nid: \"deck-sourcer\"\n---\n## q\na\n",
    )
    .unwrap();
    let out = alix_in(
        root.path(),
        home.path(),
        &["deck", "source", "list", "deck-sourcer"],
    );
    assert!(
        out.status.success(),
        "a unique id resolves: {}",
        stderr(&out)
    );
    let out = alix_in(
        root.path(),
        home.path(),
        &["deck", "source", "list", "deck-zzz"],
    );
    assert!(
        stderr(&out).contains("no deck matches `deck-zzz`"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn a_deck_source_id_cannot_resolve_outside_every_profile_root() {
    let unowned = source_workspace();
    let home = TempDir::new().unwrap();
    let owned = home.path().join("owned");
    std::fs::create_dir_all(&owned).unwrap();
    add_profile(home.path(), "main", &owned);

    let out = alix_in(
        unowned.path(),
        home.path(),
        &["deck", "source", "list", "deck-sourced"],
    );

    assert!(
        !out.status.success(),
        "an unowned id-resolved deck was accepted"
    );
    assert!(
        stderr(&out).contains("is not inside any profile's decks root"),
        "{}",
        stderr(&out)
    );
}

#[derive(Clone, Debug, PartialEq)]
enum ExampleKind {
    Plain,
    Cloze,
    ChoiceSingle,
    ChoiceMultiple,
    Table,
    LineReveal,
    Draw,
    Both,
    Diagram,
}

#[test]
fn the_guide_fences_nothing_the_example_law_cannot_see() {
    let guide = alix::authoring_guide::part(alix::authoring_guide::Part::Guide);
    let lines: Vec<&str> = guide.lines().collect();
    let mut tagged = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        assert!(
            !lines[at].trim_start().starts_with("~~~"),
            "line {}: a tilde fence hides its content from the example law: {}",
            at + 1,
            lines[at]
        );
        let ticks = lines[at].chars().take_while(|c| *c == '`').count();
        if ticks < 3 {
            at += 1;
            continue;
        }
        let run = &lines[at][..ticks];
        if lines[at].len() > ticks {
            tagged.push(&lines[at][ticks..]);
        }
        at += 1;
        while lines[at] != run {
            at += 1;
        }
        at += 1;
    }
    assert_eq!(
        vec!["sh"],
        tagged,
        "a tagged top-level fence is skipped by the example law; only the shell block may be tagged"
    );
}

fn guide_deck_examples() -> Vec<String> {
    let guide = alix::authoring_guide::part(alix::authoring_guide::Part::Guide);
    let lines: Vec<&str> = guide.lines().collect();
    let mut examples = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let ticks = lines[at].chars().take_while(|c| *c == '`').count();
        if ticks < 3 {
            at += 1;
            continue;
        }
        let run = &lines[at][..ticks];
        let bare = lines[at].len() == ticks;
        let mut body = Vec::new();
        at += 1;
        while lines[at] != run {
            body.push(lines[at]);
            at += 1;
        }
        if bare {
            examples.push(body.join("\n") + "\n");
        }
        at += 1;
    }
    examples
}

fn kinds_of(card: &alix::card::Card) -> Vec<ExampleKind> {
    let mut kinds = Vec::new();
    if card.is_blank_card() {
        kinds.push(ExampleKind::Cloze);
    }
    if !card.authored_distractors.is_empty() && !card.multiple_choice {
        kinds.push(ExampleKind::ChoiceSingle);
    }
    if card.multiple_choice {
        kinds.push(ExampleKind::ChoiceMultiple);
    }
    if card.row.is_some() {
        kinds.push(ExampleKind::Table);
    }
    if card.reveal == Some(alix::depth::Reveal::Line) {
        kinds.push(ExampleKind::LineReveal);
    }
    if card.input == Some(alix::answer::Input::Draw) {
        kinds.push(ExampleKind::Draw);
    }
    if card.direction == Some(alix::card::Direction::Both) {
        kinds.push(ExampleKind::Both);
    }
    let diagram = if card.is_blank_card() {
        !card.answer_fences.is_empty()
    } else {
        card.front.contains("```mermaid")
    };
    if diagram {
        kinds.push(ExampleKind::Diagram);
    }
    if kinds.is_empty() {
        kinds.push(ExampleKind::Plain);
    }
    kinds
}

#[test]
fn every_deck_example_in_the_guide_parses_as_its_declared_kind_and_doctor_finds_no_error() {
    use ExampleKind::*;
    // A table row carries `row` only once stamped, so kinds are read after `deck init`.
    // A masked label keeps its fence in both `front` and `answer_fences`.
    let declared: Vec<Vec<Vec<ExampleKind>>> = vec![
        vec![vec![Plain]],
        vec![vec![Plain]],
        vec![vec![Cloze]],
        vec![vec![ChoiceSingle]],
        vec![vec![ChoiceMultiple]],
        vec![vec![Table, Both]; 4],
        vec![vec![LineReveal], vec![Both], vec![Draw]],
        vec![vec![Diagram]],
        vec![vec![Cloze, Diagram]],
    ];
    let examples = guide_deck_examples();
    assert_eq!(
        declared.len(),
        examples.len(),
        "the kind table needs one row per guide example"
    );
    let dir = TempDir::new().unwrap();
    for (index, (example, expected)) in examples.iter().zip(&declared).enumerate() {
        let row = index + 1;
        let first_line = example.lines().next().unwrap_or_default();
        let file = write(dir.path(), &format!("example-{row}.md"), example);
        let initialized = alix_for(dir.path(), &["deck", "init", &file]);
        assert!(
            initialized.status.success(),
            "row {row} ({first_line}): init failed: {}",
            stderr(&initialized)
        );
        let stamped = std::fs::read_to_string(&file).unwrap();
        let cards = alix::parser::parse_str("example", &stamped).unwrap();
        let actual: Vec<Vec<ExampleKind>> = cards.iter().map(kinds_of).collect();
        assert_eq!(
            expected, &actual,
            "row {row} ({first_line}): kinds per card"
        );
        let doctor = alix_for(dir.path(), &["doctor", &file]);
        let report = stderr(&doctor);
        assert!(
            doctor.status.success(),
            "row {row} ({first_line}): doctor failed: {report}"
        );
        assert!(
            !report.lines().any(|line| line.starts_with("error:")),
            "row {row} ({first_line}): doctor reported an error: {report}"
        );
    }
}

#[test]
fn a_url_generation_whose_reply_has_sections_initializes() {
    let dir = TempDir::new().unwrap();
    let cli = fake_claude(
        dir.path(),
        "---\nlink: https://example.org/page\n---\n\n# Ownership\n\nWho frees a value.\n\n## What frees a value?\nIts owner going out of scope.\n",
    );
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "").unwrap();

    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    let out = alix_for_with_settings(
        &ws,
        &settings,
        &[
            "deck",
            "generate",
            "https://example.org/page",
            "--into",
            ws.to_str().unwrap(),
            "--output",
            "sectioned",
        ],
    );

    let deck = std::fs::read_to_string(ws.join("decks/sectioned.md")).unwrap_or_default();
    assert!(
        out.status.success(),
        "sectioned URL reply: exit {:?}\nstderr: {}\ndeck:\n{deck}",
        out.status.code(),
        stderr(&out)
    );
    assert!(
        deck.contains("<!-- id: card-"),
        "sectioned URL reply: the card carries no id: {deck}"
    );
    assert!(
        deck.contains("# Ownership\n\nWho frees a value.\n<!-- id: topic-"),
        "sectioned URL reply: the `# Ownership` section carries no topic id: {deck}"
    );
}

enum GenerationTarget {
    Workspace,
    Printed,
    Standalone,
}

const DIAGRAMS_PART_LEAD: &str =
    "**Diagrams.** A fenced code block whose info string is `mermaid` holds a";

fn generation_prompt_for(target: GenerationTarget, with_sekien: bool) -> String {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    let (cli, request) = passage_echoing_claude(dir.path(), "## Q\nA\n");
    let settings = format!("[ask]\ncommand = \"{cli}\"\ntimeout_secs = 10\n");
    install_profile_fixture(home.path(), "main", dir.path(), &settings);
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let sekien = bin.join("sekien");
    std::fs::write(&sekien, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&sekien, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = if with_sekien {
        format!("{}:/usr/bin:/bin", bin.display())
    } else {
        "/usr/bin:/bin".to_string()
    };

    let mut args = vec![
        "deck",
        "generate",
        "https://example.org/page",
        "--output",
        "drawn",
    ];
    match target {
        GenerationTarget::Workspace => args.extend(["--into", ws.to_str().unwrap()]),
        GenerationTarget::Printed => args.push("--print"),
        GenerationTarget::Standalone => {}
    }
    let out = alix_env(&args, home.path(), &[("PATH", &path)]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    std::fs::read_to_string(&request).unwrap()
}

#[test]
fn a_workspace_generation_with_sekien_found_asks_for_diagrams() {
    let prompt = generation_prompt_for(GenerationTarget::Workspace, true);

    assert!(
        prompt.contains(&alix::authoring_guide::part(
            alix::authoring_guide::Part::Diagrams
        )),
        "workspace target, sekien found: the prompt lacks the diagrams part"
    );
}

#[test]
fn a_printed_generation_never_asks_for_diagrams_even_with_sekien_found() {
    let prompt = generation_prompt_for(GenerationTarget::Printed, true);

    assert!(
        !prompt.contains(DIAGRAMS_PART_LEAD),
        "--print, sekien found: the prompt carries the diagrams part"
    );
}

#[test]
fn a_standalone_generation_never_asks_for_diagrams_even_with_sekien_found() {
    let prompt = generation_prompt_for(GenerationTarget::Standalone, true);

    assert!(
        !prompt.contains(DIAGRAMS_PART_LEAD),
        "standalone target, sekien found: the prompt carries the diagrams part"
    );
}

#[test]
fn a_workspace_generation_without_sekien_never_asks_for_diagrams() {
    let prompt = generation_prompt_for(GenerationTarget::Workspace, false);

    assert!(
        !prompt.contains(DIAGRAMS_PART_LEAD),
        "workspace target, no sekien: the prompt carries the diagrams part"
    );
}

#[test]
fn deck_guide_prints_the_guide_anchor_without_anchor_lines() {
    let source = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/include/deck-authoring-guide.md"),
    )
    .unwrap();
    let mut expected = String::new();
    let mut inside = false;
    for line in source.lines() {
        if line == "<!-- ANCHOR_END: guide -->" {
            break;
        }
        if inside && !line.starts_with("<!-- ANCHOR") {
            expected.push_str(line);
            expected.push('\n');
        }
        if line == "<!-- ANCHOR: guide -->" {
            inside = true;
        }
    }
    let out = alix(&["deck", "guide"]);
    assert!(out.status.success(), "deck guide failed: {}", stderr(&out));
    let printed = stdout(&out);
    assert!(
        !printed.contains("ANCHOR"),
        "the printed guide carries an anchor line"
    );
    assert_eq!(printed, expected, "stdout differs from the guide anchor");
}

#[test]
fn the_printed_guide_fits_its_size_budget() {
    let out = alix(&["deck", "guide"]);
    assert!(out.status.success(), "deck guide failed: {}", stderr(&out));
    let budget = 32_000;
    assert!(
        out.stdout.len() <= budget,
        "the printed guide is {} bytes, over the {budget} budget",
        out.stdout.len()
    );
}

#[cfg(target_os = "linux")]
#[test]
fn terminal_tests_pass_under_a_temp_folder_with_a_space() {
    let parent = TempDir::new().unwrap();
    let spaced = parent.path().join("local temp");
    std::fs::create_dir(&spaced).unwrap();
    let terminal_tests = [
        "no_question_writes_to_stdout",
        "reset_all_declined_in_a_terminal_preserves_the_seeded_store",
        "a_declined_reset_keeps_the_unreadable_document_it_would_have_removed",
        "a_failed_unreadable_document_removal_does_not_partially_reset_readable_members",
        "a_dormant_only_deck_reset_prompt_counts_the_schedule_it_will_delete",
        "the_first_run_profile_gets_its_token_at_its_first_start",
    ];

    let out = Command::new(std::env::current_exe().unwrap())
        .env("TMPDIR", &spaced)
        .arg("--exact")
        .args(terminal_tests)
        .output()
        .unwrap();

    assert!(
        stdout(&out).contains(&format!("{} passed", terminal_tests.len())),
        "terminal tests under a spaced temp folder: {}\n{}",
        stdout(&out),
        stderr(&out)
    );
}

// Run only with a real lookup denial. A privileged test runner can still
// search a directory despite a missing execute bit.
#[cfg(unix)]
fn profile_command_with_lookup_denied(home: &Path, path: &Path, args: &[&str]) -> Option<Output> {
    use std::os::unix::fs::PermissionsExt;
    let parent = path.parent().unwrap();
    let original = std::fs::metadata(parent).unwrap().permissions();
    std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o400)).unwrap();
    let blocked = path
        .try_exists()
        .is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied);
    let result = blocked.then(|| raw_alix_env(args, home, &[]));
    std::fs::set_permissions(parent, original).unwrap();
    if !blocked {
        eprintln!("skipped: the runner could search the directory with no execute bit");
    }
    result
}

#[cfg(unix)]
#[test]
fn rename_does_not_treat_an_inaccessible_token_folder_as_empty() {
    let home = TempDir::new().unwrap();
    add_profile(home.path(), "main", &home.path().join("decks"));
    let profiles = test_config_dir(home.path()).join("profiles");
    let file = test_token_file(home.path(), "main");
    let dest = test_token_file(home.path(), "study");
    write_token_file(home.path(), "main", "0123456789abcdef0123456789abcdef");
    let Some(out) = profile_command_with_lookup_denied(
        home.path(),
        &file,
        &["profile", "rename", "main", "study"],
    ) else {
        return;
    };
    let old_config = profiles.join("main.toml").is_file();
    let new_config = profiles.join("study.toml").is_file();
    let default = std::fs::read_to_string(profiles.join("default")).unwrap();
    let old_token = file.is_file();
    let new_token = dest.is_file();
    println!(
        "exit {:?}, config old/new {old_config}/{new_config}, default {default:?}, token file old/new {old_token}/{new_token}",
        out.status.code()
    );
    assert!(
        !out.status.success(),
        "rename reported success after an I/O error left the token behind"
    );
    assert!(old_config && !new_config && old_token && !new_token);
    assert_eq!(default.trim(), "main");
}

#[cfg(unix)]
fn check_unavailable_tutorial(rename: bool) {
    let home = TempDir::new().unwrap();
    add_profile(home.path(), "main", &home.path().join("decks"));
    let profiles = test_config_dir(home.path()).join("profiles");
    let tutorial = test_state_dir(home.path()).join("tutorial/profiles/main");
    std::fs::create_dir_all(&tutorial).unwrap();
    std::fs::write(tutorial.join("progress"), b"saved").unwrap();
    let file = test_token_file(home.path(), "main");
    write_token_file(home.path(), "main", "0123456789abcdef0123456789abcdef");
    let args = if rename {
        ["profile", "rename", "main", "study"]
    } else {
        ["profile", "remove", "main", "--yes"]
    };
    let Some(out) = profile_command_with_lookup_denied(home.path(), &tutorial, &args) else {
        return;
    };
    let progress = tutorial.join("progress").is_file();
    let old = profiles.join("main.toml").is_file();
    let new = profiles.join("study.toml").is_file();
    let old_token = file.is_file();
    let new_token = test_token_file(home.path(), "study").is_file();
    println!(
        "exit {:?}, config old/new {old}/{new}, tutorial stayed {progress}, token file old/new {old_token}/{new_token}",
        out.status.code()
    );
    assert!(
        !out.status.success(),
        "{} silently skipped unavailable tutorial progress",
        args[1]
    );
    assert!(
        progress && old_token && !new_token,
        "a failed tutorial step must stop before the token step"
    );
}

#[cfg(unix)]
#[test]
fn rename_reports_unavailable_tutorial_progress() {
    check_unavailable_tutorial(true);
}

#[cfg(unix)]
#[test]
fn remove_reports_unavailable_tutorial_progress() {
    check_unavailable_tutorial(false);
}

#[cfg(unix)]
#[test]
fn add_checks_the_default_marker_before_creating_a_profile() {
    let home = TempDir::new().unwrap();
    add_profile(home.path(), "main", &home.path().join("decks"));
    let profiles = test_config_dir(home.path()).join("profiles");
    let marker = profiles.join("default");
    let saved = home.path().join("settings/default");
    std::fs::create_dir(saved.parent().unwrap()).unwrap();
    std::fs::rename(&marker, &saved).unwrap();
    std::os::unix::fs::symlink(&saved, &marker).unwrap();
    let root = home.path().join("study-decks");
    let args = [
        "profile",
        "add",
        "study",
        "--decks-root",
        root.to_str().unwrap(),
    ];
    let Some(out) = profile_command_with_lookup_denied(home.path(), &saved, &args) else {
        return;
    };
    let config_created = profiles.join("study.toml").is_file();
    let root_created = root.exists();
    let retry = raw_alix_env(&args, home.path(), &[]);
    println!(
        "first {:?}, config {config_created}, root {root_created}, retry {:?}\n{}{}",
        out.status.code(),
        retry.status.code(),
        stderr(&out),
        stderr(&retry)
    );
    assert!(!out.status.success());
    assert_eq!("main", std::fs::read_to_string(marker).unwrap().trim());
    assert!(!config_created && !root_created && retry.status.success());
}

#[test]
fn a_first_profile_whose_default_marker_cannot_be_written_is_added_and_says_so() {
    let home = TempDir::new().unwrap();
    let profiles = test_config_dir(home.path()).join("profiles");
    std::fs::create_dir_all(profiles.join("default.tmp")).unwrap();
    let decks = home.path().join("decks");

    let out = raw_alix_env(
        &[
            "profile",
            "add",
            "main",
            "--decks-root",
            decks.to_str().unwrap(),
        ],
        home.path(),
        &[],
    );

    assert!(!out.status.success(), "stdout: {}", stdout(&out));
    assert!(
        stderr(&out).contains(
            "profile `main` is added, but it is not the default; run `alix profile default main`"
        ),
        "{}",
        stderr(&out)
    );
    assert!(profiles.join("main.toml").is_file());
    assert!(!profiles.join("default").exists());
    std::fs::remove_dir(profiles.join("default.tmp")).unwrap();
    let fixed = raw_alix_env(&["profile", "default", "main"], home.path(), &[]);
    assert!(fixed.status.success(), "stderr: {}", stderr(&fixed));
}

#[cfg(target_os = "linux")]
#[test]
fn pair_reports_an_output_write_failure() {
    use std::io::Write;
    let home = TempDir::new().unwrap();
    add_profile(home.path(), "main", &home.path().join("decks"));
    set_profile_port(home.path(), "main", 0);
    write_token_file(home.path(), "main", "0123456789abcdef0123456789abcdef");
    let mut full = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    assert_eq!(
        std::io::ErrorKind::StorageFull,
        full.write_all(b"test").unwrap_err().kind()
    );
    let out = Command::new(env!("CARGO_BIN_EXE_alix"))
        .args(["profile", "pair", "main"])
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path())
        .env("XDG_DATA_HOME", home.path())
        .env("XDG_STATE_HOME", home.path())
        .stdout(full)
        .output()
        .unwrap();
    assert!(
        !out.status.success(),
        "output rejected with ENOSPC, exit {:?}, stderr {:?}",
        out.status.code(),
        stderr(&out)
    );
}

#[cfg(unix)]
#[test]
fn pair_distinguishes_an_inaccessible_profile_from_a_missing_one() {
    let home = TempDir::new().unwrap();
    add_profile(home.path(), "main", &home.path().join("decks"));
    let file = test_config_dir(home.path()).join("profiles/main.toml");
    let Some(out) =
        profile_command_with_lookup_denied(home.path(), &file, &["profile", "pair", "main"])
    else {
        return;
    };
    assert!(file.is_file());
    assert!(!out.status.success());
    let error = stderr(&out);
    assert!(!error.contains("no profile `main`"), "{error}");
    assert!(error.contains("main.toml"), "{error}");
}

#[cfg(unix)]
#[test]
fn an_inaccessible_profile_is_not_a_first_run() {
    let home = TempDir::new().unwrap();
    add_profile(home.path(), "main", &home.path().join("decks"));
    let file = test_config_dir(home.path()).join("profiles/main.toml");
    let Some(out) = profile_command_with_lookup_denied(home.path(), &file, &[]) else {
        return;
    };
    assert!(file.is_file());
    assert!(!out.status.success());
    let error = stderr(&out);
    assert!(!error.contains("no profile yet"), "{error}");
    assert!(error.contains("profiles"), "{error}");
}

struct PullFixture {
    dir: tempfile::TempDir,
    home: tempfile::TempDir,
}

impl PullFixture {
    fn with_source_bytes(bytes: usize) -> Self {
        use std::io::Write;

        let dir = tempfile::TempDir::new().unwrap();
        let workspace = dir.path().join("library/big");
        std::fs::create_dir_all(workspace.join("decks")).unwrap();
        std::fs::create_dir_all(workspace.join("sources/deck-bigpull")).unwrap();
        std::fs::create_dir_all(dir.path().join("server-tmp")).unwrap();
        std::fs::write(workspace.join("alix.toml"), "title = \"Big\"\n").unwrap();
        std::fs::write(
            workspace.join("decks/m.md"),
            "---\nformat-version: 1\nid: deck-bigpull\n---\n## q\na\n<!-- id: card-bigpull -->\n",
        )
        .unwrap();
        let mut noise = std::io::BufWriter::new(
            std::fs::File::create(workspace.join("sources/deck-bigpull/noise.bin")).unwrap(),
        );
        let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut chunk = vec![0u8; 1024 * 1024];
        let mut written = 0;
        while written < bytes {
            for word in chunk.chunks_mut(8) {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                word.copy_from_slice(&state.to_le_bytes()[..word.len()]);
            }
            let take = chunk.len().min(bytes - written);
            noise.write_all(&chunk[..take]).unwrap();
            written += take;
        }
        noise.flush().unwrap();
        let home = tempfile::TempDir::new().unwrap();
        PullFixture { dir, home }
    }

    fn server_tmp(&self) -> PathBuf {
        self.dir.path().join("server-tmp")
    }

    fn serve(&self) -> (RunningServer, Served) {
        let mut child = RunningServer(
            profile_server_command(
                self.home.path(),
                "main",
                &self.dir.path().join("library/big"),
                "",
                &[],
            )
            .env("TMPDIR", self.server_tmp())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("failed to spawn the alix server"),
        );
        let served = take_server_port(&mut child);
        (child, served)
    }

    fn staging_folders(&self) -> Vec<PathBuf> {
        std::fs::read_dir(self.server_tmp())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("alix-sync-pull-"))
            })
            .collect()
    }
}

fn workspace_entry(served: &Served) -> String {
    let response = server_request(served, "GET", "/api/sync/entries", "");
    let text = String::from_utf8_lossy(&response);
    let body = text.split_once("\r\n\r\n").map_or("", |(_, body)| body);
    let listing: serde_json::Value = serde_json::from_str(body).unwrap();
    listing["entries"]
        .as_array()
        .and_then(|entries| {
            entries
                .iter()
                .find(|entry| entry["kind"] == "workspace")
                .and_then(|entry| entry["name"].as_str())
        })
        .unwrap_or_else(|| panic!("no workspace entry in {listing}"))
        .to_string()
}

struct PullRead {
    head: String,
    declared: Option<u64>,
    received: u64,
    stream: std::net::TcpStream,
}

fn read_pull(served: &Served, entry: &str, stop_after: Option<u64>) -> PullRead {
    use std::io::{Read, Write};

    let mut stream = std::net::TcpStream::connect(("127.0.0.1", served.port)).unwrap();
    write!(
        stream,
        "GET /api/sync/pull?entry={entry} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\nConnection: close\r\n\r\n",
        served.token
    )
    .unwrap();
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte).unwrap() == 0 {
            break;
        }
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head).to_lowercase();
    let declared = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"))
        .and_then(|value| value.trim().parse().ok());
    let mut received = 0u64;
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        if stop_after.is_some_and(|limit| received >= limit) {
            break;
        }
        let read = stream.read(&mut chunk).unwrap();
        if read == 0 {
            break;
        }
        received += read as u64;
    }
    PullRead {
        head,
        declared,
        received,
        stream,
    }
}

#[cfg(target_os = "linux")]
fn peak_resident_kib(pid: u32) -> Option<u64> {
    std::fs::read_to_string(format!("/proc/{pid}/status"))
        .ok()?
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .and_then(|value| value.trim().trim_end_matches("kB").trim().parse().ok())
}

#[test]
fn a_large_pull_does_not_hold_the_archive_in_memory() {
    #[cfg(not(target_os = "linux"))]
    {
        eprintln!("skipped: peak resident memory is read from /proc, which only Linux has");
    }
    #[cfg(target_os = "linux")]
    {
        let fixture = PullFixture::with_source_bytes(200 * 1024 * 1024);
        let (child, served) = fixture.serve();
        let entry = workspace_entry(&served);
        let pull = read_pull(&served, &entry, None);
        let peak = peak_resident_kib(child.id());
        drop(child);
        drop(fixture);
        assert_eq!(
            (pull.declared, true),
            (Some(pull.received), pull.received > 200 * 1024 * 1024),
            "declared and received bytes of the pull: {}",
            pull.head
        );
        assert!(
            peak.is_some_and(|kib| kib < 50 * 1024),
            "the server's peak resident memory after a {}-byte pull: {peak:?} KiB",
            pull.received
        );
    }
}

#[test]
fn an_abandoned_pull_releases_its_archive() {
    #[cfg(windows)]
    {
        eprintln!(
            "skipped: on Windows the staging folder is not placed by TMPDIR, and an abandoned pull can leave it (a named roadmap item)"
        );
    }
    #[cfg(not(windows))]
    {
        let fixture = PullFixture::with_source_bytes(32 * 1024 * 1024);
        let (child, served) = fixture.serve();
        let entry = workspace_entry(&served);

        let finished = read_pull(&served, &entry, None);
        drop(finished.stream);
        let after_finished = fixture.staging_folders();

        let abandoned = read_pull(&served, &entry, Some(64 * 1024));
        let during = fixture.staging_folders();
        drop(abandoned.stream);
        let mut released = false;
        for _ in 0..1000 {
            if fixture.staging_folders().is_empty() {
                released = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let health = server_request(&served, "GET", "/health", "");
        let answered = String::from_utf8_lossy(&health).starts_with("HTTP/1.1 200");
        drop(child);
        drop(fixture);

        assert_eq!(
            (Some(finished.received), true, true, 1, true, true),
            (
                finished.declared,
                after_finished.is_empty(),
                abandoned.received < abandoned.declared.unwrap_or(0),
                during.len(),
                released,
                answered
            ),
            "finished pull: declared bytes, staging released; abandoned pull: stopped early, \
             staged while open, released after the disconnect; next request answered \
             (after the finished pull: {after_finished:?}; its response head: {})",
            finished.head
        );
    }
}

#[cfg(unix)]
#[test]
fn a_denied_progress_lookup_does_not_hide_an_independent_workspace_in_list_or_stats() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new().unwrap();
    let root = dir.path();
    let loose = write(root, "loose.md", VALID_DECK);
    let members = root.join("course/decks");
    std::fs::create_dir_all(&members).unwrap();
    write(root, "course/alix.toml", "title = \"Course\"\n");
    let nested = write(
        &members,
        "nested.md",
        "---\nformat-version: 1\nid: deck-nested\ntitle: Nested\n---\n## nested question\nanswer\n<!-- id: card-nested -->\n",
    );
    for deck in [&loose, &nested] {
        deck_store(deck).save().unwrap();
    }
    let progress = root.join(".alix/progress");
    let permissions = progress.metadata().unwrap().permissions();
    std::fs::set_permissions(&progress, std::fs::Permissions::from_mode(0o400)).unwrap();
    let denied = progress
        .join("deck-mathdeck.json")
        .try_exists()
        .is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied);
    let mut wrong = Vec::new();
    for command in ["list", "stats"] {
        let single = alix_for(root, &[command, &nested]);
        let folder = alix_for(root, &[command, root.to_str().unwrap()]);
        if !single.status.success() || !stdout(&single).contains("Nested") {
            wrong.push(format!("{command} control: {}", stderr(&single)));
        } else if !stdout(&folder).contains("Nested")
            || folder.status.success()
            || !stderr(&folder).contains("loose.md")
        {
            wrong.push(format!(
                "{command}: the folder view must print the healthy deck, name the failed one \
                 on stderr and exit non-zero; got {:?}, stdout={:?}, stderr={:?}",
                folder.status.code(),
                stdout(&folder),
                stderr(&folder)
            ));
        }
    }
    std::fs::set_permissions(&progress, permissions).unwrap();
    drop(dir);
    if !denied {
        eprintln!("skipped: the runner can search the folder");
        return;
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_folder_with_one_deck_still_names_it_when_progress_is_unreadable() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    write(root, "algebra.md", VALID_DECK);
    let doc = alix::state::UserFiles::new(root).progress_for("deck-mathdeck");
    std::fs::create_dir_all(doc.parent().unwrap()).unwrap();
    std::fs::write(&doc, "{").unwrap();
    let mut failures = Vec::new();
    for command in ["list", "stats"] {
        let out = alix_for(root, &[command, root.to_str().unwrap()]);
        if out.status.success() || !stderr(&out).contains("algebra.md") {
            failures.push((command, out.status.code(), stderr(&out)));
        }
    }
    drop(dir);
    assert!(failures.is_empty(), "{failures:#?}");
}
