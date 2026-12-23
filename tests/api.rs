//! HTTP round-trip tests against the *real* `serve::run_review` loop — no
//! subprocess, no mock server. [`spawn_test_server`] binds a real HTTP
//! server on an OS-assigned loopback port, backed by a temp store and a small
//! fixture deck, and runs the actual dispatch loop on a background thread;
//! [`http`] is a tiny `std`-only HTTP/1.1 client (`Connection: close`, so a
//! plain `read_to_end` sees the whole response). This is the highest-value
//! coverage path in the whole crate — the endpoint match in `run_review` was
//! otherwise driven only in-process (`src/serve/tests.rs`), never over the
//! wire.
//!
//! Every test gets its own tempdir, its own port, and its own [`Guard`] that
//! stops the server and joins its thread on drop — so tests can run
//! concurrently (the default `cargo test` behavior) without leaking servers
//! into each other.
//!
//! Unix-only: the fake AI backend is a `/bin/sh` script. The Windows CI job
//! runs the lib persistence suites instead.
#![cfg(unix)]

use std::{
    collections::HashMap,
    ffi::OsString,
    io::{Cursor, Read, Write},
    net::{SocketAddr, TcpStream},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Barrier, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

use alix::{
    assemble::{AssembleConfig, Pacing},
    augment::AugmentCache,
    config::{Audience, Config},
    parser,
    recent::RecentDecks,
    serve::{self, BodyCap, PairInfo, ReviewOptions, RouteMethod},
    store::Store,
};
use tempfile::TempDir;

/// A parsed HTTP response: status code, header name → value (last-wins on a
/// repeated name, which none of these endpoints send), and the raw body.
struct HttpResp {
    status: u16,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

impl HttpResp {
    /// Case-insensitive header lookup (HTTP header names aren't case-sensitive).
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

const TEST_TOKEN: &str = "0123456789abcdef0123456789abcdef";

fn push_default_authorization(head: &mut String, headers: &[(&str, &str)]) {
    if !headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("authorization"))
    {
        head.push_str(&format!("Authorization: Bearer {TEST_TOKEN}\r\n"));
    }
}

/// Sends one HTTP/1.1 request over a fresh `TcpStream` and parses the
/// response. `Connection: close` is always sent, so the server closes the
/// socket after replying and a plain `read_to_end` captures the whole
/// response without needing to track `Content-Length` on the way in.
/// Carries the test token unless `headers` brings its own `Authorization`.
fn http(base: &str, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> HttpResp {
    send_http(base, method, path, headers, body, true)
}

fn http_without_token(
    base: &str,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> HttpResp {
    send_http(base, method, path, headers, body, false)
}

fn send_http(
    base: &str,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    default_token: bool,
) -> HttpResp {
    let host = base
        .strip_prefix("http://")
        .expect("spawn_test_server's base is always an http:// URL");
    let mut stream = TcpStream::connect(host).expect("connect to the test server");

    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    if default_token {
        push_default_authorization(&mut head, headers);
    }
    head.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
    stream
        .write_all(head.as_bytes())
        .expect("write the request head");
    stream.write_all(body).expect("write the request body");

    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .expect("read the response to EOF");
    parse_response(&raw)
}

/// Sends a short body while declaring a caller-selected length, then closes the
/// request half of the connection. This makes header-only rejection observable:
/// a handler that accepts the declared length proceeds with the bytes it got,
/// while an over-cap declaration is refused before body parsing.
fn http_with_declared_length(
    base: &str,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    declared_length: usize,
    body: &[u8],
) -> HttpResp {
    let host = base
        .strip_prefix("http://")
        .expect("spawn_test_server's base is always an http:// URL");
    let mut stream = TcpStream::connect(host).expect("connect to the test server");
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    push_default_authorization(&mut head, headers);
    head.push_str(&format!("Content-Length: {declared_length}\r\n\r\n"));
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(body).unwrap();
    stream.shutdown(std::net::Shutdown::Write).unwrap();

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    parse_response(&raw)
}

/// Splits a raw response on the first blank line and parses the status line
/// and headers preceding it.
fn parse_response(raw: &[u8]) -> HttpResp {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("the response has a header/body separator");
    let (head, rest) = raw.split_at(split);
    let body = rest[4..].to_vec();

    let head = String::from_utf8_lossy(head);
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or(0);
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_string(), value.trim().to_string());
        }
    }
    HttpResp {
        status,
        headers,
        body,
    }
}

/// Stops a spawned test server and joins its thread on drop, so a test can
/// never leak a listening server or a hung background thread into the rest of
/// the suite. The stop handle is sticky rather than polled, so calling it is
/// race-free regardless of what `run_review` is doing at the time.
struct Guard {
    server: serve::StopHandle,
    handle: Option<thread::JoinHandle<()>>,
    // Keeps the fixture tempdir alive for the server thread's whole lifetime;
    // also lets a test reach into the fixture's files via `dir()`.
    dir: TempDir,
}

impl Guard {
    /// The fixture's decks dir — the same path passed to the server as
    /// `decks_root`, so a test can locate files it wrote there (or that a
    /// session wrote, like a workspace's own store).
    fn dir(&self) -> &Path {
        self.dir.path()
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Guard {
    fn stop(&mut self) {
        self.server.stop();
        if let Some(handle) = self.handle.take() {
            // Propagate a server-thread panic instead of swallowing it —
            // otherwise a bug in `run_review` would fail silently, with the
            // test that triggered it reporting green. `thread::panicking()`
            // skips the resume when the current thread (the test itself) is
            // already unwinding, so this doesn't turn one panic into a
            // double-panic abort.
            if let Err(e) = handle.join()
                && !thread::panicking()
            {
                std::panic::resume_unwind(e);
            }
        }
    }
}

/// Deterministic store breakage: the store writes tmp files next to its
/// per-deck documents, so every directory under the state root loses write
/// permission (children first, since a read-only parent blocks recursion).
fn break_state_dir(root: &Path) {
    let entries: Vec<_> = std::fs::read_dir(root)
        .map(|it| it.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    for path in entries {
        if path.is_dir() {
            break_state_dir(&path);
        }
    }
    std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o555)).unwrap();
}

/// Undoes [`break_state_dir`] (parent first, so children become reachable).
fn repair_state_dir(root: &Path) {
    std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o755)).unwrap();
    let entries: Vec<_> = std::fs::read_dir(root)
        .map(|it| it.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    for path in entries {
        if path.is_dir() {
            repair_state_dir(&path);
        }
    }
}

fn state_root(dir: &Path) -> PathBuf {
    dir.to_path_buf()
}

fn private_state_root(dir: &Path) -> PathBuf {
    progress_root(dir)
        .parent()
        .expect("the progress directory has the private state root as its parent")
        .to_path_buf()
}

fn progress_root(dir: &Path) -> PathBuf {
    alix::state::UserFiles::new(state_root(dir)).progress()
}

fn recent_path(dir: &Path) -> PathBuf {
    alix::state::UserFiles::new(state_root(dir)).recent()
}

fn open_instance_store(dir: &Path) -> Store {
    let decks = alix::workspace::deck_files(dir);
    alix::state::open_stores(&decks, &state_root(dir)).unwrap()
}

fn open_deck_store(dir: &Path, deck: &str) -> Store {
    alix::state::open_store(&dir.join(deck), &state_root(dir)).unwrap()
}

/// A minimal two-card fixture deck — enough for a grade→next-state sequence
/// (grading the first card away still leaves the session in `"review"` phase
/// on the second, rather than jumping straight to `"done"`) — and enough to
/// make `run_review`'s store resolution (`assemble::store_for`, via
/// `cfg.instance_store`) do real work if a test picks it via `/api/select`.
const FIXTURE_DECK: &str = "---\nformat-version: 1\nid: \"deck-sample\"\n---\n## 2 + 2\n4\n<!-- id: card-s1 -->\n\n## 3 + 3\n6\n<!-- id: card-s2 -->\n";

/// Builds the `run_review` options over one fixture deck living in `dir`,
/// mirroring (in miniature) what `src/cli/launch.rs` wires up for the real
/// CLI — enough for a test to drive `/api/select`, `/api/browse`, etc. in
/// later tests, not just the deck-agnostic endpoints exercised here.
fn pairing_url(base: &str, token: &str) -> String {
    format!("{base}/?token={token}")
}

fn review_options(base: &str, auth: &str) -> ReviewOptions {
    let pair_url = pairing_url(base, auth);
    let config = Config::default();
    ReviewOptions {
        keys: config.keys,
        picker: config.picker,
        browse: config.browse,
        exam: config.exam,
        ai: config.ai,
        generate: config.generate,
        // The adult default — the same wiring `src/cli/launch.rs` uses. A kids
        // server differs only in which page `/` serves and the tutor's voice;
        // every `/api/*` route below is audience-agnostic.
        audience: config.serve.audience,
        auth: auth.to_string(),
        profile: "test".to_string(),
        config_files: vec![],
        log_path: Some(PathBuf::from("/state/alix-test.log")),
        pair: PairInfo {
            url: pair_url,
            lan: false,
        },
        tutorial_base: None,
        // Callers always overwrite this via a `..` struct-update once they
        // know the fixture's own store path — see `spawn_test_server_fixture`
        // / `spawn_full_server`.
        cfg: AssembleConfig {
            review: config.review,
            ask: config.ask,
            pacing: Pacing {
                max_session: 10,
                new_cards_percent: 30,
            },
            instance_store: None,
            profile: Some("test".to_string()),
        },
    }
}

/// Spins up a real `run_review` server on an OS-assigned loopback port,
/// backed by a temp store and [`FIXTURE_DECK`], and returns its base URL
/// (`http://127.0.0.1:<port>`) plus a [`Guard`] that stops it on drop. `/api/*`
/// requires [`TEST_TOKEN`], which [`http`] sends — see [`spawn_test_server_with`]
/// for a server with another token.
fn spawn_test_server() -> (String, Guard) {
    spawn_test_server_with(TEST_TOKEN)
}

/// Like [`spawn_test_server`], but requires `token` on `/api/*`,
/// exactly like a token-guarded profile launch — for exercising the 401 path
/// over real HTTP.
fn spawn_test_server_with(token: &str) -> (String, Guard) {
    spawn_test_server_fixture(token, |_dir| {})
}

/// Like [`spawn_test_server_with`], but runs `extra` against the decks dir
/// right after [`FIXTURE_DECK`] is written and before the server starts —
/// lets a test add its own fixture files (e.g. a workspace folder) alongside
/// `sample.md`.
fn spawn_test_server_fixture(token: &str, extra: impl FnOnce(&Path)) -> (String, Guard) {
    spawn_test_server_impl(token, extra, open_instance_store)
}

/// Like [`spawn_test_server_fixture`], but opens the instance store the way
/// `src/cli/launch.rs` boots it (`assemble::open_store_tolerant`: an aggregate open
/// tolerant of unreadable documents), not for the fixture decks, for tests
/// whose fixture damages a progress document before the server starts.
fn spawn_test_server_booted(extra: impl FnOnce(&Path)) -> (String, Guard) {
    spawn_test_server_impl(TEST_TOKEN, extra, |dir| {
        alix::assemble::open_store_tolerant(Some(state_root(dir))).unwrap()
    })
}

fn spawn_test_server_impl(
    token: &str,
    extra: impl FnOnce(&Path),
    open: impl FnOnce(&Path) -> Store,
) -> (String, Guard) {
    spawn_test_server_impl_with(token, extra, open, |_dir, _options| {})
}

fn spawn_test_server_impl_with(
    token: &str,
    extra: impl FnOnce(&Path),
    open: impl FnOnce(&Path) -> Store,
    configure: impl FnOnce(&Path, &mut ReviewOptions),
) -> (String, Guard) {
    let dir = TempDir::new().unwrap();
    let deck_path = dir.path().join("sample.md");
    std::fs::write(&deck_path, FIXTURE_DECK).unwrap();
    extra(dir.path());
    let (base, stop_handle, handle) = launch_over(dir.path(), token, open, configure);
    (
        base,
        Guard {
            server: stop_handle,
            handle: Some(handle),
            dir,
        },
    )
}

fn restart_test_server(mut guard: Guard) -> (String, Guard) {
    guard.stop();
    let (base, server, handle) =
        launch_over(guard.dir(), TEST_TOKEN, open_instance_store, |_, _| {});
    guard.server = server;
    guard.handle = Some(handle);
    (base, guard)
}

fn launch_over(
    dir: &Path,
    token: &str,
    open: impl FnOnce(&Path) -> Store,
    configure: impl FnOnce(&Path, &mut ReviewOptions),
) -> (String, serve::StopHandle, thread::JoinHandle<()>) {
    let store_path = state_root(dir);
    let store = open(dir);
    let recent = RecentDecks::load(recent_path(dir));
    let decks_root = dir.to_path_buf();

    let addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let server = serve::bind(addr).unwrap();
    let port = server.local_addr().port();
    let base = format!("http://127.0.0.1:{port}");
    let mut opts = review_options(&base, token);
    configure(dir, &mut opts);
    // `/api/select` runs the real classifier/assembler (`assemble::select`);
    // give it the default pacing (max_session 10, new_cards_percent 30), and
    // pin the instance store to this fixture's own state root.
    let opts = ReviewOptions {
        cfg: AssembleConfig {
            pacing: Pacing {
                max_session: 10,
                new_cards_percent: 30,
            },
            instance_store: Some(store_path),
            ..opts.cfg
        },
        ..opts
    };

    let stop_handle = server.stop_handle();
    let handle = thread::spawn(move || {
        let _ = serve::run_review(store, recent, decks_root, server, opts);
    });
    (base, stop_handle, handle)
}

/// Five single-line, distinct-answer cards, twice: `choice.md` (for the
/// augment-generation tests, un-augmented) and `choice-armed.md` (for the
/// choose/order tests, with cached AI distractors so a Recognize session
/// builds a real pick). Identity is the token, so the two copies carry
/// DISTINCT literal tokens (c1.. vs ca1..) to keep their ids apart.
/// Distractors are never sampled from
/// sibling answers, so only the armed copy renders choices. See
/// [`spawn_full_server_fixture`].
const CHOICE_DECK: &str = "---\nformat-version: 1\nid: \"deck-choice\"\n---\n## 1 + 1\n2\n<!-- id: card-c1 -->\n\n## 2 + 2\n4\n<!-- id: card-c2 -->\n\n\
                           ## 3 + 3\n6\n<!-- id: card-c3 -->\n\n## 4 + 4\n8\n<!-- id: card-c4 -->\n\n\
                           ## 5 + 5\n10\n<!-- id: card-c5 -->\n";
const CHOICE_ARMED_DECK: &str = "---\nformat-version: 1\nid: \"deck-choicearmed\"\n---\n## 1 + 1\n2\n<!-- id: card-ca1 -->\n\n## 2 + 2\n4\n<!-- id: card-ca2 -->\n\n\
                                 ## 3 + 3\n6\n<!-- id: card-ca3 -->\n\n## 4 + 4\n8\n<!-- id: card-ca4 -->\n\n\
                                 ## 5 + 5\n10\n<!-- id: card-ca5 -->\n";

/// A stamped five-row card table, no augment cache: at Recognize its picks
/// come from column sampling alone, and the header renders as context.
const TABLE_DECK: &str = "---\nformat-version: 1\nid: \"deck-vocabtable\"\n---\n\
## German numbers\n| word | meaning |\n|---|---|\n\
| eins | one | <!-- r:aaaaa2 -->\n\
| zwei | two | <!-- r:aaaaa3 -->\n\
| drei | three | <!-- r:aaaaa4 -->\n\
| vier | four | <!-- r:aaaaa5 -->\n\
| fünf | five | <!-- r:aaaaa6 -->\n\
<!-- cards -->\n\
<!-- id: card-vt1 -->\n";

/// [`TABLE_DECK`]'s front → back, mirroring [`choice_answer`].
fn table_answer(front: &str) -> &'static str {
    match front {
        "eins" => "one",
        "zwei" => "two",
        "drei" => "three",
        "vier" => "four",
        "fünf" => "five",
        other => panic!("not a TABLE_DECK front: {other}"),
    }
}

/// [`CHOICE_DECK`]'s authored front → back, so a test can find which option is
/// correct without hard-coding a queue order the shuffle doesn't guarantee.
fn choice_answer(front: &str) -> &'static str {
    match front {
        "1 + 1" => "2",
        "2 + 2" => "4",
        "3 + 3" => "6",
        "4 + 4" => "8",
        "5 + 5" => "10",
        other => panic!("not a CHOICE_DECK front: {other}"),
    }
}

/// A two-hop predict-and-verify trace over [`TRACE_SOURCE`], for the trace
/// endpoint family; mirrors `src/serve/tests.rs`'s
/// `trace_deck` fixture in miniature (kept to two hops; that's enough to
/// exercise a hop transition without a bigger fixture to maintain).
const TRACE_DECK: &str = "---\nformat-version: 1\nid: \"deck-trace\"\ntrace: how it works\ncite:\n  - src: .\n---\n\
## Predict the first hop\n\
it reads the first line\n\
<!-- given: line — the input line -->\n\
<!-- at: src:source.txt:1 fingerprint: cs615fzjbx3tt -->\n\
<!-- id: card-t1 -->\n\
## Predict the second hop\n\
it reads line two\n\
<!-- at: src:source.txt:2 fingerprint: cmzzvv56nw01q -->\n\
<!-- id: card-t2 -->\n";
const TRACE_SOURCE: &str = "first\nsecond\nthird\n";

/// Richer than [`spawn_test_server`]: the same server, but its
/// decks dir also carries the choice fixture twice — `choice.md` (seen, no
/// cached distractors, for the augment-generation tests) and `choice-armed.md`
/// (seen
/// with cached AI distractors, so a Recognize-depth session quizzes it as a real
/// multiple-choice — see `current_question`, `src/serve/dto.rs`) — and
/// [`TRACE_DECK`] (routed to a real `TraceSession` by the real
/// classifier in `assemble::select`, for the trace family).
///
/// `ask_command`, when `Some`, points `[ask] command` at a fake CLI (see this
/// module's `fake_reply`); `None` keeps every AI path off, which is what every
/// non-AI test in this family wants.
fn spawn_full_server(ask_command: Option<&Path>) -> (String, Guard) {
    spawn_full_server_fixture(ask_command, |_dir| {}, |_opts| {})
}

/// Like [`spawn_full_server`], but runs `extra` against the decks dir before
/// the server starts — lets a test add its own fixture files (e.g. a
/// workspace folder) alongside the standard decks.
fn spawn_full_server_fixture(
    ask_command: Option<&Path>,
    extra: impl FnOnce(&Path),
    tune: impl FnOnce(&mut ReviewOptions),
) -> (String, Guard) {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("sample.md"), FIXTURE_DECK).unwrap();
    std::fs::write(dir.path().join("choice.md"), CHOICE_DECK).unwrap();
    std::fs::write(dir.path().join("choice-armed.md"), CHOICE_ARMED_DECK).unwrap();
    std::fs::write(dir.path().join("vocab-table.md"), TABLE_DECK).unwrap();
    std::fs::write(dir.path().join("trace.md"), TRACE_DECK).unwrap();
    std::fs::write(dir.path().join("source.txt"), TRACE_SOURCE).unwrap();
    extra(dir.path());
    let store_path = state_root(dir.path());

    // Two copies of the choice deck with distinct literal tokens → distinct
    // card ids: `choice.md` is seen but NOT augmented, so the
    // augment-generation tests still have `choices` warm items to build;
    // `choice-armed.md` is seen AND carries a full set of cached AI
    // distractors, so the choose/order tests render a real pick. Distractors
    // are never sampled from siblings, so the cache is the only way to arm a
    // pick. They are non-numeric, so none collides with a card's own numeric
    // answer and gets dropped as a duplicate.
    {
        let decks = alix::workspace::deck_files(dir.path())
            .into_iter()
            .map(|path| alix::deck::Deck::load(path).unwrap())
            .collect::<Vec<_>>();
        let deck_paths = decks
            .iter()
            .map(|deck| deck.path.clone())
            .collect::<Vec<_>>();
        let mut seed = alix::state::open_stores(&deck_paths, &store_path).unwrap();
        let mut aug = AugmentCache::open_for_decks(dir.path(), &decks).unwrap();
        for card in parser::parse_str("choice.md", CHOICE_DECK).unwrap() {
            seed.get_or_insert(&card.id().unwrap());
        }
        for card in parser::parse_str("choice-armed.md", CHOICE_ARMED_DECK).unwrap() {
            seed.get_or_insert(&card.id().unwrap());
            aug.set_distractors(
                &card.id().unwrap(),
                vec!["wrong a".into(), "wrong b".into(), "wrong c".into()],
                card.content_fingerprint,
            );
        }
        seed.save().unwrap();
        aug.save().unwrap();
    }

    let (base, server, handle) = launch_full_server(dir.path(), ask_command, tune);
    (
        base,
        Guard {
            server,
            handle: Some(handle),
            dir,
        },
    )
}

fn launch_full_server(
    dir: &Path,
    ask_command: Option<&Path>,
    tune: impl FnOnce(&mut ReviewOptions),
) -> (String, serve::StopHandle, thread::JoinHandle<()>) {
    let store = open_instance_store(dir);
    let recent = RecentDecks::load(recent_path(dir));
    let decks_root = dir.to_path_buf();

    let addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let server = serve::bind(addr).unwrap();
    let port = server.local_addr().port();
    let base = format!("http://127.0.0.1:{port}");
    let mut opts = review_options(&base, TEST_TOKEN);
    if let Some(cmd) = ask_command {
        opts.cfg.ask.command = cmd.to_str().unwrap().to_string();
    }
    // A picked trace deck traces (predict → verify) via the real
    // classifier/assembler (`assemble::select`).
    let mut opts = ReviewOptions {
        cfg: AssembleConfig {
            pacing: Pacing {
                max_session: 10,
                new_cards_percent: 30,
            },
            instance_store: Some(state_root(dir)),
            ..opts.cfg
        },
        ..opts
    };
    tune(&mut opts);

    let stop_handle = server.stop_handle();
    let handle = thread::spawn(move || {
        let _ = serve::run_review(store, recent, decks_root, server, opts);
    });
    (base, stop_handle, handle)
}

fn restart_full_server(mut guard: Guard, ask_command: Option<&Path>) -> (String, Guard) {
    guard.stop();
    let (base, server, handle) = launch_full_server(guard.dir(), ask_command, |_opts| {});
    guard.server = server;
    guard.handle = Some(handle);
    (base, guard)
}

/// Serializes tests that write + exec a fake CLI: a concurrent fork would
/// inherit the briefly write-open script fd and fail `exec` with `ETXTBSY` —
/// the same hazard `src/testutil.rs::exec_lock` guards against for the lib's
/// own AI tests. That helper is `pub(crate)` (crate-private) and therefore
/// unreachable from this integration test, so it's replicated here in
/// miniature (this file's own fake-CLI setup).
static EXEC_LOCK: Mutex<()> = Mutex::new(());

fn exec_lock() -> std::sync::MutexGuard<'static, ()> {
    EXEC_LOCK.lock().unwrap_or_else(|p| p.into_inner())
}

/// Writes a fake `claude` CLI at `<dir>/fake-claude` that drains stdin (the
/// prompt always arrives that way for the Claude backend — draining first
/// avoids a broken-pipe race) then prints `reply` verbatim, and returns its
/// path. Mirrors `src/testutil.rs::fake_reply` in miniature (see
/// `EXEC_LOCK`'s doc for why that one isn't reachable from here).
fn fake_reply(dir: &Path, reply: &str) -> PathBuf {
    let out = dir.join("fake-reply");
    std::fs::write(&out, reply).unwrap();
    let path = dir.join("fake-claude");
    std::fs::write(
        &path,
        // The script pins its own `PATH` before doing anything else: this
        // test's `EXEC_LOCK` is a *different* lock than `PATH_LOCK` (see
        // below), so a test here can spawn this script concurrently with a
        // `with_empty_path` test that has pinned the process `PATH` to an
        // empty dir. Without a hardcoded `PATH`, `cat` would fail to resolve
        // in that window, skipping the `cat >/dev/null` stdin drain and
        // reopening the EPIPE race this script exists to avoid.
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\ncat >/dev/null\ncat {}\n",
            out.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn fake_reply_capturing_prompt(dir: &Path, reply: &str) -> (PathBuf, PathBuf) {
    let out = dir.join("fake-reply");
    let prompt = dir.join("prompt.log");
    std::fs::write(&out, reply).unwrap();
    let path = dir.join("fake-claude");
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\ncat > {prompt}\ncat {out}\n",
            prompt = prompt.display(),
            out = out.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    (path, prompt)
}

fn fake_reply_capturing_prompt_and_cwd(dir: &Path, reply: &str) -> (PathBuf, PathBuf, PathBuf) {
    let out = dir.join("fake-reply");
    let prompt = dir.join("prompt.log");
    let cwd = dir.join("cwd.log");
    std::fs::write(&out, reply).unwrap();
    let path = dir.join("fake-claude");
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\npwd > {cwd}\ncat > {prompt}\ncat {out}\n",
            cwd = cwd.display(),
            prompt = prompt.display(),
            out = out.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    (path, prompt, cwd)
}

fn add_grounded_tutor_fixture(dir: &Path) {
    let deck_path = dir.join("grounded.md");
    std::fs::write(dir.join("source.txt"), "source context\n").unwrap();
    std::fs::write(
        &deck_path,
        "---\nformat-version: 1\nid: \"deck-grounded\"\ncite:\n  - src: .\n---\n\
         ## server authored front\nserver authored back\n> [!NOTE]\n> authored note sentinel\n\
         <!-- at: src:source.txt:1 -->\n<!-- id: card-grounded -->\n",
    )
    .unwrap();
    let deck = alix::deck::Deck::load(&deck_path).unwrap();
    let card = deck.cards.first().unwrap();
    let mut cache = AugmentCache::open_for_deck(&deck).unwrap();
    cache.set_note(
        "card-grounded",
        "augmentation note sentinel".to_string(),
        card.content_fingerprint,
    );
    cache.save().unwrap();
    alix::personal::append_note(
        &deck_path,
        "deck-grounded",
        "card-grounded",
        &["personal sidecar note sentinel".to_string()],
    )
    .unwrap();
}

fn add_frozen_tutor_fixture(dir: &Path) {
    let workspace = dir.join("frozen-workspace");
    let decks = workspace.join("decks");
    let assets = workspace.join("assets/deck-frozen");
    std::fs::create_dir_all(&decks).unwrap();
    std::fs::create_dir_all(&assets).unwrap();
    std::fs::write(workspace.join("alix.toml"), "").unwrap();
    let bytes = b"fn frozen_sentinel() {}\n";
    let object = alix::assets::object_name(bytes, "rs");
    std::fs::write(assets.join(&object), bytes).unwrap();
    let fingerprint = alix::source::format_locator_fingerprint(alix::source::excerpt_fingerprint(
        &alix::source::Excerpt {
            path: PathBuf::from("src/lib.rs"),
            lines: vec![(1, "fn frozen_sentinel() {}".to_string())],
            truncated: false,
        },
    ));
    std::fs::write(
        decks.join("frozen.md"),
        format!(
            "---\nformat-version: 1\nid: \"deck-frozen\"\ncite:\n  - src: missing-source-root\n---\n\
             ## frozen front\nfrozen back\n\
             <!-- at: src:src/lib.rs:1 fingerprint: {fingerprint} asset: {object} -->\n\
             <!-- id: card-frozen -->\n"
        ),
    )
    .unwrap();
}

/// Polls `GET path` (bounded: up to 5s, 20ms apart) until `done` accepts the
/// parsed body, returning it — for the handful of endpoints that kick a
/// background job (`thinking`/a phase change) rather than answering inline.
/// Panics (failing the test) rather than looping forever if a job never
/// settles.
/// Ceiling for every condition wait here: it exists to stop a hang from
/// wedging the suite, never to measure speed. Spawning subprocesses and
/// round-tripping fifos takes far longer on a loaded machine, so a tight
/// bound turns CPU contention into a red test.
const HANG_BUDGET: Duration = Duration::from_secs(30);

/// Generates the exam ahead (the browser's "Generate exam") and waits until
/// it is ready to take.
fn prepare_exam(base: &str, body: &str) {
    let resp = post_json(base, "/api/exam/generate", body);
    assert_eq!(
        200,
        resp.status,
        "generate: {}",
        String::from_utf8_lossy(&resp.body)
    );
    let deck = serde_json::from_str::<serde_json::Value>(body).unwrap()["deck"].clone();
    let list = poll_until(base, "/api/exam/preparing", |b| {
        b["jobs"].as_array().is_some_and(|l| {
            l.iter()
                .any(|p| p["deck"] == deck && p["state"] != "generating")
        })
    });
    let entry = list["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["deck"] == deck)
        .unwrap();
    assert_eq!("ready", entry["state"], "prepared: {list}");
}

fn poll_until(
    base: &str,
    path: &str,
    done: impl Fn(&serde_json::Value) -> bool,
) -> serde_json::Value {
    for _ in 0..1500 {
        let resp = http(base, "GET", path, &[], &[]);
        let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
        if done(&body) {
            return body;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("{path} did not settle within the poll budget");
}

fn get_json(base: &str, path: &str) -> serde_json::Value {
    let resp = http(base, "GET", path, &[], &[]);
    serde_json::from_slice(&resp.body).unwrap()
}

/// Serializes tests that pin `PATH` (magic-wormhole's install-hint tests):
/// `wormhole` is installed on some dev machines but not in CI, so
/// `POST /api/share`/`/api/receive` must see a deliberately empty `PATH` for
/// the call to deterministically hit the "not installed" spawn-failure arm
/// either way. This only serializes the two `with_empty_path` tests against
/// *each other* — it does not make the underlying `env::set_var`/`remove_var`
/// calls sound; see [`PathGuard`] for the honest picture of what risk that
/// leaves.
static PATH_LOCK: Mutex<()> = Mutex::new(());

/// RAII guard that restores the process `PATH` (present-or-absent) on drop —
/// including when a panic unwinds through the holding scope. Without this,
/// an assertion failing inside [`with_empty_path`]'s closure would skip a
/// plain post-call restore and leave `PATH` pinned to the empty tempdir for
/// the rest of this test binary's process: tests share one process, and the
/// harness catches the panic in a higher frame, so nothing else would put
/// `PATH` back before every later subprocess-spawning test ran.
struct PathGuard {
    original: Option<OsString>,
    _lock: MutexGuard<'static, ()>,
}

impl Drop for PathGuard {
    fn drop(&mut self) {
        // SAFETY: not actually sound in general — `std::env::set_var`/
        // `remove_var` are unsafe because Unix-likes have no thread-safe way
        // to *read* the environment, so any concurrent reader anywhere in
        // the process (not just another writer) can race a write. `cargo
        // test` runs this suite's tests concurrently, and other tests do
        // read the environment while this guard is alive elsewhere in the
        // binary. Two reader classes matter here: in-process readers (e.g.
        // every `TempDir::new()` reads `TMPDIR` via `env::var_os`), and child
        // processes spawned while `PATH` is pinned — a spawn resolves its
        // interpreter/binary through the `PATH` it inherits at spawn time
        // (see `src/ask.rs`'s `Command::new`, which inherits the parent
        // environment), so a fake-CLI test spawning concurrently (under its
        // own, different lock — see `EXEC_LOCK`) could land inside this
        // window and fail to resolve its own interpreter. `PATH_LOCK` only
        // keeps the two `with_empty_path` tests from mutating `PATH` at the
        // same time as each other; it does nothing for either reader class.
        // The risk is accepted here rather than eliminated: the mutated
        // window is a handful of instructions, this is test-only code, the
        // race is benign in practice on Linux/glibc (a reader observes
        // either the old or the new value, not a torn one), and avoiding it
        // for real would need subprocess isolation this crate has no
        // dependency budget for. (The fake-CLI script itself is additionally
        // hardened against this — see `fake_reply`'s hardcoded `PATH`.)
        match self.original.take() {
            Some(p) => unsafe { std::env::set_var("PATH", p) },
            None => unsafe { std::env::remove_var("PATH") },
        }
    }
}

/// Runs `f` with `PATH` set to `dir` (a directory that deliberately has no
/// `wormhole` executable) for the call's duration, restoring the original
/// `PATH` — even if `f` panics — via [`PathGuard`]'s drop.
/// Creates a fifo while holding [`PATH_LOCK`]: `with_empty_path` blanks the
/// process `PATH` for its duration, and a bare `mkfifo` lookup racing that
/// window fails with NotFound. Readers of `PATH` must serialize against its
/// writers, which is the risk `PathGuard` documents but cannot remove.
fn mkfifo_at(path: &Path) {
    let _lock = PATH_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    assert!(
        std::process::Command::new("mkfifo")
            .arg(path)
            .status()
            .expect("mkfifo runs")
            .success()
    );
}

/// Releases a fake process parked on `read _ < fifo`. Opening a fifo
/// write-only blocks inside `open` until a reader arrives, and these tests
/// kill that reader on purpose, so a lost race wedges the whole suite behind
/// [`exec_lock`] rather than failing. Opening read-write cannot block: this
/// process is itself the reader `open` would wait for.
fn release_fifo(fifo: &Path) {
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(fifo)
        .expect("a fifo opens read-write whether or not anything reads it");
    file.write_all(b"go\n")
        .expect("the release byte is written");
}

fn with_empty_path<R>(dir: &Path, f: impl FnOnce() -> R) -> R {
    let lock = PATH_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let original = std::env::var_os("PATH");
    let _guard = PathGuard {
        original,
        _lock: lock,
    };
    // SAFETY: see `PathGuard::drop` — same accepted, documented risk (races
    // concurrent environment *readers* elsewhere in this process; not fully
    // eliminated by `PATH_LOCK`).
    unsafe { std::env::set_var("PATH", dir) };
    f()
}

#[test]
fn version_reports_the_profile_for_every_server() {
    for profile in ["main", "study"] {
        let (base, _guard) = spawn_test_server_impl_with(
            TEST_TOKEN,
            |_dir| {},
            open_instance_store,
            |_dir, options| {
                options.profile = profile.to_string();
                options.cfg.profile = Some(profile.to_string());
            },
        );

        let resp = http(&base, "GET", "/api/version", &[], &[]);

        assert_eq!(200, resp.status, "{profile}");
        assert_eq!(
            Some("application/json; charset=utf-8"),
            resp.header("Content-Type")
        );
        let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
        assert!(body.get("version").is_some(), "body: {body}");
        assert_eq!(profile, body["profile"], "body: {body}");
        assert!(
            body["root_id"]
                .as_str()
                .is_some_and(|id| id.starts_with("root-") && id.len() == 31),
            "body: {body}"
        );
    }
}

fn sync_root_id(base: &str) -> String {
    let response = http(base, "GET", "/api/version", &[], &[]);
    assert_eq!(200, response.status);
    serde_json::from_slice::<serde_json::Value>(&response.body).unwrap()["root_id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn sync_document(deck_id: &str, device: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "version": 1,
        "deck_id": deck_id,
        "subject": "deck.md",
        "revision": 99,
        "cards": {},
        "writer": {"device": device, "at_ms": 7}
    }))
    .unwrap()
}

fn sync_push(
    base: &str,
    deck_id: &str,
    root_id: &str,
    pulled_revision: &str,
    body: &[u8],
) -> HttpResp {
    http(
        base,
        "POST",
        &format!("/api/sync/push?deck={deck_id}"),
        &[
            ("X-Alix-Root", root_id),
            ("X-Alix-Pulled-Revision", pulled_revision),
        ],
        body,
    )
}

#[test]
fn sync_entries_and_pull_carry_one_root_and_exact_rootless_manifest() {
    let (base, guard) = spawn_test_server();
    let version = http(&base, "GET", "/api/version", &[], &[]);
    let root_id = serde_json::from_slice::<serde_json::Value>(&version.body).unwrap()["root_id"]
        .as_str()
        .unwrap()
        .to_string();

    let entries = http(&base, "GET", "/api/sync/entries", &[], &[]);
    assert_eq!(200, entries.status);
    let entries_json: serde_json::Value = serde_json::from_slice(&entries.body).unwrap();
    assert_eq!(root_id, entries_json["root_id"]);
    let sample = entries_json["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == "sample.md")
        .unwrap();
    assert_eq!("deck", sample["kind"]);
    assert_eq!(1, sample["members"]);

    let pull = http(&base, "GET", "/api/sync/pull?entry=sample.md", &[], &[]);
    assert_eq!(200, pull.status);
    assert_eq!(Some("application/zip"), pull.header("Content-Type"));
    assert_eq!(Some("no-store"), pull.header("Cache-Control"));
    let content_length = pull.body.len().to_string();
    assert_eq!(Some(content_length.as_str()), pull.header("Content-Length"));
    let mut archive = zip::ZipArchive::new(Cursor::new(&pull.body)).unwrap();
    let mut names: Vec<String> = (0..archive.len())
        .map(|index| archive.by_index(index).unwrap().name().unwrap().to_string())
        .collect();
    names.sort();
    assert!(names.contains(&"sample.md".to_string()), "{names:?}");
    assert!(names.contains(&".alix/pull.json".to_string()), "{names:?}");
    assert!(!names.iter().any(|name| name == ".alix-deck-share.json"));
    assert!(!names.iter().any(|name| name.ends_with("recent.json")));
    assert!(!names.iter().any(|name| name.ends_with("sync.toml")));
    let mut manifest_bytes = Vec::new();
    archive
        .by_name(".alix/pull.json")
        .unwrap()
        .read_to_end(&mut manifest_bytes)
        .unwrap();
    let manifest: alix::sync::SyncPullManifest = serde_json::from_slice(&manifest_bytes).unwrap();
    assert_eq!(root_id, manifest.root_id);
    assert_eq!("deck", manifest.kind);
    assert_eq!(
        sample["unpacked_bytes"].as_u64().unwrap(),
        manifest.files.iter().map(|file| file.bytes).sum::<u64>()
    );
    let mut manifested: Vec<String> = manifest
        .files
        .iter()
        .map(|file| file.path.clone())
        .chain(std::iter::once(".alix/pull.json".to_string()))
        .collect();
    manifested.sort();
    assert_eq!(names, manifested);
    assert!(guard.dir().join(".alix/sync.toml").is_file());
}

const FROZEN_DECK_ID: &str = "deck-travel1";

/// A workspace `frozen/` whose one member owns a frozen source with a roots
/// file, the shape every travel surface must carry minus that roots file.
fn write_frozen_workspace(dir: &Path) -> String {
    let root = dir.join("frozen");
    std::fs::create_dir_all(root.join("decks")).unwrap();
    std::fs::write(root.join("alix.toml"), "title = \"Frozen\"\n").unwrap();
    let deck = root.join("decks").join("facts.md");
    std::fs::write(
        &deck,
        format!(
            "---\nformat-version: 1\nid: \"{FROZEN_DECK_ID}\"\n---\n# Alpha\n<!-- id: \
             topic-alpha1 -->\n\n## q\na\n<!-- id: card-c1 -->\n"
        ),
    )
    .unwrap();
    let live = root.join("live");
    std::fs::create_dir_all(&live).unwrap();
    let file = live.join("notes.txt");
    std::fs::write(&file, b"the source\n").unwrap();
    let report = alix::sources::commands::add(
        alix::sources::commands::AddRequest {
            deck: &deck,
            files: vec![file],
            root: Some(("sdk".to_string(), live)),
            key: None,
            topics: vec!["topic-alpha1".to_string()],
        },
        &alix::config::ExamConfig::default(),
    )
    .unwrap();
    let roots = root
        .join(alix::sources::ROOT)
        .join(FROZEN_DECK_ID)
        .join(alix::sources::ROOTS);
    assert!(
        roots.is_file(),
        "the fixture has a roots file to leave home"
    );
    format!("{}.txt", report.added[0].0)
}

fn zip_names(body: &[u8]) -> Vec<String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(body)).unwrap();
    let mut names: Vec<String> = (0..archive.len())
        .map(|index| archive.by_index(index).unwrap().name().unwrap().to_string())
        .collect();
    names.sort();
    names
}

fn zip_entry(body: &[u8], name: &str) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(Cursor::new(body)).unwrap();
    let mut bytes = Vec::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    bytes
}

#[test]
fn sync_carries_sources_and_never_the_roots_file() {
    let mut copy = String::new();
    let (base, _guard) =
        spawn_test_server_fixture(TEST_TOKEN, |dir| copy = write_frozen_workspace(dir));
    let manifest_rel = format!("sources/{FROZEN_DECK_ID}/manifest.toml");
    let copy_rel = format!("sources/{FROZEN_DECK_ID}/{copy}");
    let roots_rel = format!("sources/{FROZEN_DECK_ID}/manifest.local.toml");

    let entries = http(&base, "GET", "/api/sync/entries", &[], &[]);
    assert_eq!(200, entries.status);
    let entries_json: serde_json::Value = serde_json::from_slice(&entries.body).unwrap();
    let frozen = entries_json["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == "frozen")
        .unwrap();

    let pull = http(&base, "GET", "/api/sync/pull?entry=frozen", &[], &[]);
    assert_eq!(200, pull.status);
    let names = zip_names(&pull.body);
    assert!(
        names.contains(&manifest_rel),
        "sync pull: the manifest travels: {names:?}"
    );
    assert!(
        names.contains(&copy_rel),
        "sync pull: the copy travels: {names:?}"
    );
    assert!(
        !names.contains(&roots_rel),
        "sync pull: the roots file never travels: {names:?}"
    );
    let manifest: alix::sync::SyncPullManifest =
        serde_json::from_slice(&zip_entry(&pull.body, ".alix/pull.json")).unwrap();
    let mut manifested: Vec<String> = manifest
        .files
        .iter()
        .map(|file| file.path.clone())
        .chain(std::iter::once(".alix/pull.json".to_string()))
        .collect();
    manifested.sort();
    assert_eq!(
        names, manifested,
        "sync pull: the manifest lists exactly the archive"
    );
    assert_eq!(
        frozen["unpacked_bytes"].as_u64().unwrap(),
        manifest.files.iter().map(|file| file.bytes).sum::<u64>(),
        "sync entries: unpacked_bytes counts the sources it will send"
    );
}

#[test]
fn share_zip_omits_sources_unless_asked_and_never_sends_the_roots_file() {
    let mut copy = String::new();
    let (base, _guard) =
        spawn_test_server_fixture(TEST_TOKEN, |dir| copy = write_frozen_workspace(dir));

    let omitted = http(&base, "GET", "/api/share/zip?deck=frozen", &[], &[]);
    assert_eq!(200, omitted.status);
    let names = zip_names(&omitted.body);
    assert!(
        names.iter().any(|name| name.ends_with("decks/facts.md")),
        "share zip: the deck travels: {names:?}"
    );
    assert!(
        !names.iter().any(|name| name.contains("sources/")),
        "share zip: sources stay home by default: {names:?}"
    );

    let carried = http(
        &base,
        "GET",
        "/api/share/zip?deck=frozen&with_sources=1",
        &[],
        &[],
    );
    assert_eq!(200, carried.status);
    let names = zip_names(&carried.body);
    assert!(
        names
            .iter()
            .any(|name| name.ends_with(&format!("sources/{FROZEN_DECK_ID}/manifest.toml"))),
        "share zip with sources: the manifest travels: {names:?}"
    );
    assert!(
        names
            .iter()
            .any(|name| name.ends_with(&format!("sources/{FROZEN_DECK_ID}/{copy}"))),
        "share zip with sources: the copy travels: {names:?}"
    );
    assert!(
        !names
            .iter()
            .any(|name| name.ends_with("manifest.local.toml")),
        "share zip with sources: the roots file never travels: {names:?}"
    );
}

#[test]
fn sync_push_accepts_none_then_conflicts_and_backs_up_an_equal_revision() {
    let (base, guard) = spawn_test_server();
    let root_id = sync_root_id(&base);
    let body = sync_document("deck-sample", "phone");
    let push = |pulled: &str| sync_push(&base, "deck-sample", &root_id, pulled, &body);

    let first = push("none");
    assert_eq!(200, first.status);
    assert_eq!(
        1,
        serde_json::from_slice::<serde_json::Value>(&first.body).unwrap()["revision"]
    );
    let progress = progress_root(guard.dir()).join("deck-sample.json");
    let first_bytes = std::fs::read(&progress).unwrap();
    assert!(!progress.with_extension("json.bak").exists());

    let conflict = push("none");
    assert_eq!(409, conflict.status);
    let conflict: serde_json::Value = serde_json::from_slice(&conflict.body).unwrap();
    assert_eq!(1, conflict["desktop_revision"]);
    assert_eq!(serde_json::Value::Null, conflict["pulled_revision"]);
    assert_eq!(first_bytes, std::fs::read(&progress).unwrap());

    let second = push("1");
    assert_eq!(200, second.status);
    assert_eq!(
        2,
        serde_json::from_slice::<serde_json::Value>(&second.body).unwrap()["revision"]
    );
    assert_eq!(
        first_bytes,
        std::fs::read(progress.with_extension("json.bak")).unwrap()
    );
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(progress).unwrap()).unwrap();
    assert_eq!(2, saved["revision"], "the body revision is ignored");
    assert_eq!("phone", saved["writer"]["device"]);
}

#[test]
fn sync_push_refusal_law_checks_root_headers_body_and_deck_before_writing() {
    let (base, guard) = spawn_test_server();
    let root_id = sync_root_id(&base);
    let body = sync_document("deck-sample", "phone");
    let progress = progress_root(guard.dir()).join("deck-sample.json");
    let assert_untouched = |step: &str| {
        assert!(!progress.exists(), "{step}: no document is written");
        assert!(
            !progress.with_extension("json.bak").exists(),
            "{step}: no backup is written"
        );
    };

    let missing_root = http(
        &base,
        "POST",
        "/api/sync/push?deck=deck-sample",
        &[("X-Alix-Pulled-Revision", "none")],
        &body,
    );
    assert_eq!(412, missing_root.status, "missing root: status");
    assert_eq!(
        root_id,
        serde_json::from_slice::<serde_json::Value>(&missing_root.body).unwrap()["root_id"],
        "missing root: response names the served root"
    );
    assert_untouched("missing root");

    let wrong_root = sync_push(
        &base,
        "deck-sample",
        "root-11111111111111111111111111",
        "none",
        &body,
    );
    assert_eq!(412, wrong_root.status, "wrong root: status");
    assert_untouched("wrong root");

    for pulled in ["", "00", "+1", "-1", "18446744073709551615"] {
        let response = sync_push(&base, "deck-sample", &root_id, pulled, &body);
        assert_eq!(400, response.status, "pulled header {pulled:?}: status");
        assert_untouched(&format!("pulled header {pulled:?}"));
    }
    let missing_pulled = http(
        &base,
        "POST",
        "/api/sync/push?deck=deck-sample",
        &[("X-Alix-Root", root_id.as_str())],
        &body,
    );
    assert_eq!(400, missing_pulled.status, "missing pulled header: status");
    assert_untouched("missing pulled header");

    let wrong_body = sync_document("deck-other", "phone");
    let invalid_bodies: [(&str, &[u8]); 3] = [
        ("malformed body", b"{"),
        ("wrong body deck id", &wrong_body),
        (
            "unknown body key",
            br#"{"version":1,"deck_id":"deck-sample","subject":"deck.md","revision":0,"cards":{},"writer":null,"extra":true}"#,
        ),
    ];
    for (step, invalid) in invalid_bodies {
        let response = sync_push(&base, "deck-sample", &root_id, "none", invalid);
        assert_eq!(400, response.status, "{step}: status");
        assert_untouched(step);
    }

    let absent_with_revision = sync_push(&base, "deck-sample", &root_id, "7", &body);
    assert_eq!(409, absent_with_revision.status, "r + no document: status");
    let conflict: serde_json::Value = serde_json::from_slice(&absent_with_revision.body).unwrap();
    assert_eq!(serde_json::Value::Null, conflict["desktop_revision"]);
    assert_eq!(7, conflict["pulled_revision"]);
    assert_eq!(serde_json::Value::Null, conflict["desktop_writer"]);
    assert_untouched("r + no document");

    let unknown_body = sync_document("deck-unknown", "phone");
    let unknown = sync_push(&base, "deck-unknown", &root_id, "none", &unknown_body);
    assert_eq!(404, unknown.status, "unknown served deck: status");
    assert_untouched("unknown served deck");
}

#[test]
fn sync_root_refusal_precedes_loading_an_unreadable_desktop_document() {
    let malformed = b"not json\n".to_vec();
    let (base, guard) = spawn_test_server_booted(|dir| {
        let progress = progress_root(dir).join("deck-sample.json");
        std::fs::create_dir_all(progress.parent().unwrap()).unwrap();
        std::fs::write(progress, &malformed).unwrap();
    });
    let root_id = sync_root_id(&base);
    let body = sync_document("deck-sample", "phone");
    let progress = progress_root(guard.dir()).join("deck-sample.json");

    let missing = http(
        &base,
        "POST",
        "/api/sync/push?deck=deck-sample",
        &[("X-Alix-Pulled-Revision", "none")],
        &body,
    );
    assert_eq!(412, missing.status, "missing root refuses before load");
    assert_eq!(malformed, std::fs::read(&progress).unwrap());

    let wrong = sync_push(
        &base,
        "deck-sample",
        "root-11111111111111111111111111",
        "none",
        &body,
    );
    assert_eq!(412, wrong.status, "wrong root refuses before load");
    assert_eq!(malformed, std::fs::read(&progress).unwrap());

    let matching = sync_push(&base, "deck-sample", &root_id, "none", &body);
    assert_eq!(500, matching.status, "matching root reaches the load error");
    assert_eq!(malformed, std::fs::read(&progress).unwrap());
    assert!(!progress.with_extension("json.bak").exists());
}

#[test]
fn law_review_server_sync_push_cap_accepts_its_boundary_and_refuses_one_more() {
    let (base, guard) = spawn_test_server();
    let root_id = sync_root_id(&base);
    let body = sync_document("deck-sample", "phone");
    let headers = [
        ("X-Alix-Root", root_id.as_str()),
        ("X-Alix-Pulled-Revision", "none"),
    ];

    let over = http_with_declared_length(
        &base,
        "POST",
        "/api/sync/push?deck=deck-sample",
        &headers,
        serve::SYNC_PUSH_BODY_CAP + 1,
        &body,
    );
    assert_eq!(
        413, over.status,
        "one byte over the cap is refused by its header"
    );
    let progress = progress_root(guard.dir()).join("deck-sample.json");
    assert!(!progress.exists());
    assert!(!progress.with_extension("json.bak").exists());

    let short = http_with_declared_length(
        &base,
        "POST",
        "/api/sync/push?deck=deck-sample",
        &headers,
        serve::SYNC_PUSH_BODY_CAP,
        &body,
    );
    assert_eq!(
        400, short.status,
        "a body that ends before its declared length is refused"
    );
    assert!(!progress.exists());

    let mut padded = body.clone();
    padded.resize(serve::SYNC_PUSH_BODY_CAP, b' ');
    let boundary = sync_push(&base, "deck-sample", &root_id, "none", &padded);
    assert_eq!(
        200, boundary.status,
        "a complete document of exactly the cap remains admissible"
    );
    assert!(
        progress.exists(),
        "the accepted boundary request is committed"
    );
}

#[test]
fn sync_push_refuses_a_deck_id_served_by_two_entries_as_ambiguous() {
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        std::fs::write(
            dir.join("alias.md"),
            "---\nformat-version: 1\nid: deck-sample\n---\n## alias\na\n<!-- id: card-alias -->\n",
        )
        .unwrap();
    });
    let root_id = sync_root_id(&base);

    let response = sync_push(
        &base,
        "deck-sample",
        &root_id,
        "none",
        &sync_document("deck-sample", "phone"),
    );

    assert_eq!(400, response.status);
    let progress = progress_root(guard.dir()).join("deck-sample.json");
    assert!(!progress.exists());
    assert!(!progress.with_extension("json.bak").exists());
}

#[test]
fn external_recent_entry_is_absent_from_sync_and_its_deck_push_is_not_found() {
    let outside = TempDir::new().unwrap();
    let external = outside.path().join("external.md");
    std::fs::write(
        &external,
        "---\nformat-version: 1\nid: deck-external\n---\n## outside\na\n<!-- id: card-external -->\n",
    )
    .unwrap();
    let external_for_fixture = external.clone();
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, move |dir| {
        let mut recent = RecentDecks::load(recent_path(dir));
        recent.record(&[external_for_fixture], 1);
        recent.save().unwrap();
    });
    let root_id = sync_root_id(&base);

    let entries = http(&base, "GET", "/api/sync/entries", &[], &[]);
    assert_eq!(200, entries.status);
    let body: serde_json::Value = serde_json::from_slice(&entries.body).unwrap();
    assert!(
        body["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["name"] != "external.md"),
        "external recent rows do not belong to this served root: {body}"
    );
    let response = sync_push(
        &base,
        "deck-external",
        &root_id,
        "none",
        &sync_document("deck-external", "phone"),
    );
    assert_eq!(404, response.status);
    assert!(
        !progress_root(guard.dir())
            .join("deck-external.json")
            .exists()
    );
}

#[test]
fn simultaneous_sync_pushes_have_one_winner_with_and_without_a_document() {
    for (step, existing_revision, pulled) in [("absent", None, "none"), ("existing", Some(5), "5")]
    {
        let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
            if let Some(revision) = existing_revision {
                let path = progress_root(dir).join("deck-sample.json");
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                let mut document: serde_json::Value =
                    serde_json::from_slice(&sync_document("deck-sample", "desktop")).unwrap();
                document["revision"] = revision.into();
                std::fs::write(path, serde_json::to_vec(&document).unwrap()).unwrap();
            }
        });
        let root_id = sync_root_id(&base);
        let progress = progress_root(guard.dir()).join("deck-sample.json");
        let before = std::fs::read(&progress).ok();
        let barrier = Arc::new(Barrier::new(3));
        let mut threads = Vec::new();
        for device in ["phone-a", "phone-b"] {
            let base = base.clone();
            let root_id = root_id.clone();
            let barrier = Arc::clone(&barrier);
            threads.push(thread::spawn(move || {
                let body = sync_document("deck-sample", device);
                barrier.wait();
                (
                    device,
                    sync_push(&base, "deck-sample", &root_id, pulled, &body),
                )
            }));
        }
        barrier.wait();
        let responses: Vec<_> = threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect();
        let statuses: Vec<_> = responses
            .iter()
            .map(|(_, response)| response.status)
            .collect();
        assert_eq!(
            1,
            statuses.iter().filter(|status| **status == 200).count(),
            "{step}: one push wins: {statuses:?}"
        );
        assert_eq!(
            1,
            statuses.iter().filter(|status| **status == 409).count(),
            "{step}: one push conflicts: {statuses:?}"
        );
        let winner = responses
            .iter()
            .find(|(_, response)| response.status == 200)
            .unwrap()
            .0;
        let disk: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&progress).unwrap()).unwrap();
        assert_eq!(
            winner, disk["writer"]["device"],
            "{step}: winner reaches disk"
        );
        assert_eq!(
            existing_revision.unwrap_or(0) + 1,
            disk["revision"],
            "{step}: exactly one revision commits"
        );
        match before {
            Some(before) => assert_eq!(
                before,
                std::fs::read(progress.with_extension("json.bak")).unwrap(),
                "{step}: the winner backs up the exact previous document"
            ),
            None => assert!(
                !progress.with_extension("json.bak").exists(),
                "{step}: the first document has no backup"
            ),
        }
    }
}

#[test]
fn sync_push_overlapping_a_desktop_grade_has_one_persistence_winner() {
    let (base, guard) = spawn_test_server();
    assert_eq!(200, select_fixture(&base).status);
    let progress = progress_root(guard.dir()).join("deck-sample.json");

    let first_grade = post_gated(&base, "/api/grade", r#"{"grade":"passed"}"#);
    assert_eq!(200, first_grade.status);
    assert!(
        !progress.with_extension("json.bak").exists(),
        "an ordinary desktop grade never creates a sync backup"
    );
    let before = std::fs::read(&progress).unwrap();
    let before_json: serde_json::Value = serde_json::from_slice(&before).unwrap();
    let pulled = before_json["revision"].as_u64().unwrap().to_string();
    let root_id = sync_root_id(&base);
    let state = http(&base, "GET", "/api/state", &[], &[]);
    let study_revision =
        serde_json::from_slice::<serde_json::Value>(&state.body).unwrap()["study_revision"]
            .as_u64()
            .unwrap()
            .to_string();
    let barrier = Arc::new(Barrier::new(3));

    let push_thread = {
        let base = base.clone();
        let root_id = root_id.clone();
        let pulled = pulled.clone();
        let barrier = Arc::clone(&barrier);
        thread::spawn(move || {
            let body = sync_document("deck-sample", "phone");
            barrier.wait();
            sync_push(&base, "deck-sample", &root_id, &pulled, &body)
        })
    };
    let grade_thread = {
        let base = base.clone();
        let barrier = Arc::clone(&barrier);
        thread::spawn(move || {
            barrier.wait();
            http(
                &base,
                "POST",
                "/api/grade",
                &[
                    ("Content-Type", "application/json"),
                    ("X-Alix-Study-Revision", &study_revision),
                ],
                br#"{"grade":"passed"}"#,
            )
        })
    };
    barrier.wait();
    let push = push_thread.join().unwrap();
    let grade = grade_thread.join().unwrap();

    assert_eq!(200, grade.status, "the grade returns a state payload");
    let grade_body: serde_json::Value = serde_json::from_slice(&grade.body).unwrap();
    match push.status {
        200 => {
            assert!(
                grade_body["save_error"]
                    .as_str()
                    .is_some_and(|error| error.contains("stale progress revision")),
                "a winning push makes the overlapping desktop save visibly stale: {grade_body}"
            );
            let disk: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&progress).unwrap()).unwrap();
            assert_eq!("phone", disk["writer"]["device"]);
            assert_eq!(
                before,
                std::fs::read(progress.with_extension("json.bak")).unwrap(),
                "the winning push backs up the pre-race desktop document"
            );
        }
        409 => {
            assert_eq!(
                serde_json::Value::Null,
                grade_body["save_error"],
                "a winning grade saves normally"
            );
            assert!(
                !progress.with_extension("json.bak").exists(),
                "a refused push and winning desktop grade create no backup"
            );
        }
        status => panic!("push must either win or conflict, got {status}"),
    }
}

#[test]
fn accepted_sync_push_is_the_base_of_the_next_desktop_grade() {
    let (base, guard) = spawn_test_server();
    assert_eq!(200, select_fixture(&base).status);
    let progress = progress_root(guard.dir()).join("deck-sample.json");

    let first_grade = post_gated(&base, "/api/grade", r#"{"grade":"passed"}"#);
    assert_eq!(200, first_grade.status, "the first desktop grade succeeds");
    let mut pushed: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&progress).unwrap()).unwrap();
    assert!(
        pushed["cards"].get("card-s2").is_none(),
        "desktop has no state for the second card before the phone push: {pushed}"
    );
    let desktop_revision = pushed["revision"].as_u64().unwrap();
    pushed["cards"]["card-s2"] = serde_json::json!({"introduced_ms": 4242});
    pushed["writer"] = serde_json::json!({"device": "phone", "at_ms": 7});

    let root_id = sync_root_id(&base);
    let push = sync_push(
        &base,
        "deck-sample",
        &root_id,
        &desktop_revision.to_string(),
        &serde_json::to_vec(&pushed).unwrap(),
    );
    assert_eq!(200, push.status, "the phone push is accepted");
    let pushed_revision =
        serde_json::from_slice::<serde_json::Value>(&push.body).unwrap()["revision"]
            .as_u64()
            .unwrap();
    assert_eq!(desktop_revision + 1, pushed_revision);

    let selected = select_fixture(&base);
    assert_eq!(200, selected.status, "desktop can select after the push");
    let selected: serde_json::Value = serde_json::from_slice(&selected.body).unwrap();
    assert_eq!(
        "card-s2", selected["card"]["id"],
        "the fresh desktop session loads the card state supplied by the push: {selected}"
    );
    let after_select: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&progress).unwrap()).unwrap();
    let selected_revision = after_select["revision"].as_u64().unwrap();
    assert_eq!(
        pushed_revision + 1,
        selected_revision,
        "the fresh selection advances from the accepted pushed revision"
    );
    assert_eq!(
        4242, after_select["cards"]["card-s2"]["introduced_ms"],
        "the fresh selection preserves the pushed second-card state"
    );
    let second_grade = post_gated(&base, "/api/grade", r#"{"grade":"passed"}"#);
    assert_eq!(200, second_grade.status, "the next desktop grade succeeds");
    let second_grade: serde_json::Value = serde_json::from_slice(&second_grade.body).unwrap();
    assert_eq!(
        serde_json::Value::Null,
        second_grade["save_error"],
        "the fresh session must not save through the stale pre-push store: {second_grade}"
    );

    let disk: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&progress).unwrap()).unwrap();
    assert_eq!(
        selected_revision + 1,
        disk["revision"],
        "the desktop grade advances from the fresh selection revision"
    );
    assert_eq!(
        4242, disk["cards"]["card-s2"]["introduced_ms"],
        "the desktop grade preserves the pushed second-card state"
    );
}

#[test]
fn accepted_sync_push_and_progress_restore_are_a_conflict_visible_round_trip() {
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        let progress = progress_root(dir).join("deck-sample.json");
        std::fs::create_dir_all(progress.parent().unwrap()).unwrap();
        let mut document: serde_json::Value =
            serde_json::from_slice(&sync_document("deck-sample", "desktop")).unwrap();
        document["revision"] = 3.into();
        std::fs::write(progress, serde_json::to_vec(&document).unwrap()).unwrap();
    });
    let root_id = sync_root_id(&base);
    let progress = progress_root(guard.dir()).join("deck-sample.json");
    let backup = progress.with_extension("json.bak");
    let before = std::fs::read(&progress).unwrap();

    let pushed = sync_push(
        &base,
        "deck-sample",
        &root_id,
        "3",
        &sync_document("deck-sample", "phone-one"),
    );
    assert_eq!(200, pushed.status);
    let phone_one = std::fs::read(&progress).unwrap();
    assert_eq!(before, std::fs::read(&backup).unwrap());

    let report = alix::library::restore_deck(&guard.dir().join("sample.md"), guard.dir()).unwrap();
    assert!(
        !report.deck,
        "a pushed-progress restore does not swap deck text"
    );
    assert!(report.progress, "the pushed-progress backup is swapped");
    assert!(!report.augment);
    assert_eq!(before, std::fs::read(&progress).unwrap());
    assert_eq!(phone_one, std::fs::read(&backup).unwrap());

    let stale_phone = sync_push(
        &base,
        "deck-sample",
        &root_id,
        "4",
        &sync_document("deck-sample", "phone-one"),
    );
    assert_eq!(409, stale_phone.status);
    let conflict: serde_json::Value = serde_json::from_slice(&stale_phone.body).unwrap();
    assert_eq!(3, conflict["desktop_revision"]);
    assert_eq!(4, conflict["pulled_revision"]);
    assert_eq!(before, std::fs::read(&progress).unwrap());
    assert_eq!(phone_one, std::fs::read(&backup).unwrap());

    alix::library::restore_deck(&guard.dir().join("sample.md"), guard.dir()).unwrap();
    assert_eq!(phone_one, std::fs::read(&progress).unwrap());
    assert_eq!(before, std::fs::read(&backup).unwrap());

    let second = sync_push(
        &base,
        "deck-sample",
        &root_id,
        "4",
        &sync_document("deck-sample", "phone-two"),
    );
    assert_eq!(200, second.status);
    assert_eq!(
        phone_one,
        std::fs::read(&backup).unwrap(),
        "a second accepted push replaces the one-generation backup"
    );
    let final_document: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&progress).unwrap()).unwrap();
    assert_eq!(5, final_document["revision"]);
    assert_eq!("phone-two", final_document["writer"]["device"]);
}

/// `POST`s a JSON body — the shape every mutating `/api/*` endpoint expects
/// (`Content-Type` doesn't gate anything server-side, but sending it is
/// honest about what's on the wire).
fn post_json(base: &str, path: &str, json: &str) -> HttpResp {
    http(
        base,
        "POST",
        path,
        &[("Content-Type", "application/json")],
        json.as_bytes(),
    )
}

/// Posts a card-relative mutation with the current `study_revision` echoed,
/// the way both web clients do. Tests that probe missing or stale echoes use
/// raw [`http`] instead.
fn post_gated(base: &str, path: &str, json: &str) -> HttpResp {
    let state = http(base, "GET", "/api/state", &[], &[]);
    let body: serde_json::Value = serde_json::from_slice(&state.body).unwrap_or_default();
    let revision = body["study_revision"].as_u64().unwrap_or(0).to_string();
    http(
        base,
        "POST",
        path,
        &[
            ("Content-Type", "application/json"),
            ("X-Alix-Study-Revision", &revision),
        ],
        json.as_bytes(),
    )
}

/// Posts a multiple-choice pick the way both web clients do: the revision
/// echoed in the header and the id of the card on screen in the body. Tests
/// that probe a missing or mismatched card id build the body themselves.
fn post_choice(base: &str, index: usize) -> HttpResp {
    let state = http(base, "GET", "/api/state", &[], &[]);
    let body: serde_json::Value = serde_json::from_slice(&state.body).unwrap_or_default();
    let revision = body["study_revision"].as_u64().unwrap_or(0).to_string();
    let card = body["card"]["id"].as_str().unwrap_or_default();
    http(
        base,
        "POST",
        "/api/choose",
        &[
            ("Content-Type", "application/json"),
            ("X-Alix-Study-Revision", &revision),
        ],
        format!(r#"{{"index":{index},"card":"{card}"}}"#).as_bytes(),
    )
}

/// Selects [`FIXTURE_DECK`] (by its fixed file name, `sample.md`) and returns
/// the resulting `StateDto` response — the common first step of every
/// review-loop test below.
fn select_fixture(base: &str) -> HttpResp {
    post_json(base, "/api/select", r#"{"deck":"sample.md"}"#)
}

#[test]
fn a_rejected_exam_start_keeps_the_active_progress_store() {
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, write_animals_workspace);
    assert_eq!(200, select_fixture(&base).status);

    let progress = progress_root(guard.dir()).join("deck-sample.json");
    let before: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&progress).unwrap()).unwrap();

    let rejected = post_json(&base, "/api/exam/start", r#"{"deck":"animals/one.md"}"#);
    assert_eq!(409, rejected.status);

    let introduced = post_gated(&base, "/api/introduce", "{}");
    assert_eq!(200, introduced.status);

    let after: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&progress).unwrap()).unwrap();
    assert!(
        after["revision"].as_u64().unwrap() > before["revision"].as_u64().unwrap(),
        "the accepted mutation must save through the still-active store: before={before}, after={after}"
    );
}

#[test]
fn a_workspace_whose_manifest_fails_to_parse_lists_as_an_error_row_with_no_members() {
    let (base, _guard) = spawn_full_server_fixture(
        None,
        |dir| {
            let ws = dir.join("broken");
            std::fs::create_dir_all(ws.join("decks")).unwrap();
            std::fs::write(ws.join("alix.toml"), "title = \"Broken\"\nexam = \"x\"\n").unwrap();
            std::fs::write(
                ws.join("decks/m.md"),
                "---\nformat-version: 1\nid: \"deck-brokenm\"\n---\n## q\na\n<!-- id: card-brokenm -->\n",
            )
            .unwrap();
        },
        |_| {},
    );

    let response = http(&base, "GET", "/api/decks", &[], &[]);
    assert_eq!(200, response.status);
    let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    let row = body["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .chain(body["folders"].as_array().unwrap())
        .find(|row| row["name"] == "broken")
        .unwrap_or_else(|| panic!("the broken workspace row: {body}"))
        .clone();
    assert_eq!("error", row["state"], "{row}");
    assert!(
        row["meta"]
            .as_str()
            .is_some_and(|meta| meta.contains("unknown field `exam`")),
        "the row carries the parse message: {row}"
    );
    assert_eq!(serde_json::json!([]), row["members"], "{row}");
}

#[test]
fn an_active_workspace_listing_reads_the_progress_owner_projection() {
    fn member_row(base: &str) -> serde_json::Value {
        let response = http(base, "GET", "/api/decks", &[], &[]);
        assert_eq!(200, response.status);
        let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
        body["workspaces"]
            .as_array()
            .unwrap()
            .iter()
            .find(|workspace| workspace["name"] == "animals")
            .unwrap()
            .get("members")
            .and_then(serde_json::Value::as_array)
            .unwrap()
            .iter()
            .find(|member| member["name"] == "animals/one.md")
            .unwrap()
            .clone()
    }

    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, write_animals_workspace);
    let selected = post_json(&base, "/api/select", r#"{"deck":"animals/one.md"}"#);
    assert_eq!(200, selected.status);
    assert_eq!(200, post_gated(&base, "/api/introduce", "{}").status);

    let before = member_row(&base);
    let progress = guard
        .dir()
        .join("animals/.alix/progress/deck-animalone.json");
    let parked = progress.with_extension("json.parked");
    std::fs::rename(&progress, &parked).unwrap();

    let after = member_row(&base);
    std::fs::rename(&parked, &progress).unwrap();
    assert_eq!(
        before, after,
        "the active Progress owner projection must remain authoritative while the on-disk document is temporarily unavailable"
    );
}

#[test]
fn an_inactive_workspace_listing_reads_the_progress_owner_projection() {
    fn member_row(base: &str) -> serde_json::Value {
        let response = http(base, "GET", "/api/decks", &[], &[]);
        assert_eq!(200, response.status);
        let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
        body["workspaces"]
            .as_array()
            .unwrap()
            .iter()
            .find(|workspace| workspace["name"] == "animals")
            .unwrap()
            .get("members")
            .and_then(serde_json::Value::as_array)
            .unwrap()
            .iter()
            .find(|member| member["name"] == "animals/one.md")
            .unwrap()
            .clone()
    }

    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, write_animals_workspace);
    let selected = post_json(&base, "/api/select", r#"{"deck":"animals/one.md"}"#);
    assert_eq!(200, selected.status);
    assert_eq!(200, post_gated(&base, "/api/introduce", "{}").status);
    assert_eq!(200, post_gated(&base, "/api/deselect", "{}").status);

    let before = member_row(&base);
    let progress = guard
        .dir()
        .join("animals/.alix/progress/deck-animalone.json");
    let parked = progress.with_extension("json.parked");
    std::fs::rename(&progress, &parked).unwrap();

    let after = member_row(&base);
    std::fs::rename(&parked, &progress).unwrap();
    assert_eq!(
        before, after,
        "the Progress owner must project non-active documents too, rather than silently resurrecting their decks as new"
    );
}

#[test]
fn a_reset_reaches_the_listing_past_the_retained_workspace_snapshot() {
    fn member_row(base: &str) -> serde_json::Value {
        let response = http(base, "GET", "/api/decks", &[], &[]);
        assert_eq!(200, response.status);
        let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
        body["workspaces"]
            .as_array()
            .unwrap()
            .iter()
            .find(|workspace| workspace["name"] == "animals")
            .unwrap()
            .get("members")
            .and_then(serde_json::Value::as_array)
            .unwrap()
            .iter()
            .find(|member| member["name"] == "animals/one.md")
            .unwrap()
            .clone()
    }

    let (base, _guard) = spawn_test_server_fixture(TEST_TOKEN, write_animals_workspace);
    let selected = post_json(&base, "/api/select", r#"{"deck":"animals/one.md"}"#);
    assert_eq!(200, selected.status);
    assert_eq!(200, post_gated(&base, "/api/introduce", "{}").status);
    assert_eq!(200, post_gated(&base, "/api/deselect", "{}").status);

    // Park the WORKSPACE AGGREGATE, not just the member document: a
    // workspace augment open installs the aggregate and its close retains
    // it under the progress directory, the key a member reset's document
    // eviction cannot reach.
    let opened = post_json(&base, "/api/augment/open", r#"{"deck":"animals"}"#);
    assert_eq!(
        200,
        opened.status,
        "body: {}",
        String::from_utf8_lossy(&opened.body)
    );
    let closed = post_json(&base, "/api/augment/close", "{}");
    assert_eq!(
        200,
        closed.status,
        "body: {}",
        String::from_utf8_lossy(&closed.body)
    );

    let before = member_row(&base);
    assert_eq!(
        "started", before["state"],
        "the introduction must be visible pre-reset: {before}"
    );
    assert_eq!(
        false, before["reviewable"],
        "precondition: the introduction cooldown leaves nothing due: {before}"
    );
    assert_eq!(
        true, before["crammable"],
        "a deck whose cards are all in cooldown still offers a cram, which is \
         what keeps the picker's depth control reachable: {before}"
    );

    let reset = post_json(&base, "/api/reset", r#"{"deck":"animals/one.md"}"#);
    assert_eq!(200, reset.status);
    let cleared: serde_json::Value = serde_json::from_slice(&reset.body).unwrap();
    assert_eq!(
        1, cleared["cards_cleared"],
        "the reset must clear the introduced card: {cleared}"
    );

    let after = member_row(&base);
    assert_eq!(
        "new", after["state"],
        "the listing must serve the reset state, not the retained pre-reset snapshot: {after}"
    );
    assert_eq!(
        true, after["reviewable_recall"],
        "the reset deck must be startable again (this gates the picker's row actions): {after}"
    );
}

/// A named import destination resolves to that workspace's member dir, not
/// the served root: a misresolved destination silently misfiles the deck.
#[test]
fn importing_into_a_named_workspace_lands_in_that_workspace() {
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, write_animals_workspace);
    let resp = post_json(
        &base,
        "/api/import",
        r###"{"name":"geo.md","text":"## q?\na\n","dest":"animals"}"###,
    );
    assert_eq!(
        200,
        resp.status,
        "body: {}",
        String::from_utf8_lossy(&resp.body)
    );
    assert!(
        guard.dir().join("animals/decks/geo.md").is_file(),
        "the import must land in the named workspace's member dir"
    );
    assert!(
        !guard.dir().join("geo.md").exists(),
        "the import must not land in the served root"
    );
}

/// Uploads are strict: a deck that does not parse is refused with a 400 and
/// the placed file is removed, never kept half-imported.
#[test]
fn importing_a_malformed_deck_is_refused_and_leaves_no_file() {
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, write_animals_workspace);
    let resp = post_json(
        &base,
        "/api/import",
        r###"{"name":"broken.md","text":"## a question with no answer\n"}"###,
    );
    assert_eq!(400, resp.status);
    assert!(
        !guard.dir().join("broken.md").exists(),
        "a refused import must not leave the file behind"
    );
}

/// A plain folder (a grouping dir without `alix.toml`) has no store of its
/// own: its member rows read the served root store. A wrong store choice
/// leaves every folder member without status.
#[test]
fn a_folder_members_row_reads_the_served_root_store() {
    let (base, _guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        let folder = dir.join("animals");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("one.md"),
            "---\nformat-version: 1\nid: \"deck-folderone\"\n---\n## q1\na1\n<!-- id: card-fq1 -->\n",
        )
        .unwrap();
    });
    let selected = post_json(&base, "/api/select", r#"{"deck":"animals/one.md"}"#);
    assert_eq!(200, selected.status);
    assert_eq!(200, post_gated(&base, "/api/introduce", "{}").status);

    let response = http(&base, "GET", "/api/decks", &[], &[]);
    assert_eq!(200, response.status);
    let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    let member = body["folders"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["label"] == "animals")
        .unwrap_or_else(|| panic!("the folder groups its members; body: {body}"))["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "animals/one.md")
        .unwrap()
        .clone();
    assert_eq!(
        "started", member["state"],
        "a folder member's progress lives in the root store; member: {member}"
    );
}

/// A select on the damaged deck must be rejected because a fresh session
/// would mint new progress over the unreadable document; the damage is
/// scoped per document, so the sibling row and its session stay untouched.
#[test]
fn an_unreadable_progress_document_reds_out_its_row_and_review_is_refused() {
    let (base, _guard) = spawn_test_server_booted(|dir| {
        std::fs::write(
            dir.join("other.md"),
            "---\nformat-version: 1\nid: \"deck-other\"\n---\n## 1 + 1\n2\n<!-- id: card-o1 -->\n",
        )
        .unwrap();
        let progress = progress_root(dir);
        std::fs::create_dir_all(&progress).unwrap();
        std::fs::write(progress.join("deck-other.json"), "{ corrupt").unwrap();
    });

    let response = http(&base, "GET", "/api/decks", &[], &[]);
    assert_eq!(
        200, response.status,
        "the server must boot and list over the damaged document"
    );
    let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    let row = |name: &str| {
        body["recent"]
            .as_array()
            .unwrap()
            .iter()
            .find(|deck| deck["name"] == name)
            .unwrap_or_else(|| panic!("{name} row missing; body: {body}"))
            .clone()
    };
    let other = row("other.md");
    assert_eq!("error", other["state"], "row: {other}");
    assert_eq!(
        "progress for this deck cannot be read; run alix doctor", other["meta"],
        "row: {other}"
    );
    assert_eq!(false, other["reviewable"], "row: {other}");
    let sample = row("sample.md");
    assert_ne!(
        "error", sample["state"],
        "the sibling must not red out: {sample}"
    );
    assert_eq!(true, sample["reviewable"], "row: {sample}");

    let refused = post_json(&base, "/api/select", r#"{"deck":"other.md"}"#);
    assert_eq!(
        400, refused.status,
        "review on the damaged deck must be refused"
    );
    assert_eq!(
        200,
        select_fixture(&base).status,
        "the sibling must still start a session"
    );

    let after_select = http(&base, "GET", "/api/decks", &[], &[]);
    assert_eq!(200, after_select.status);
    let body: serde_json::Value = serde_json::from_slice(&after_select.body).unwrap();
    let other = body["recent"]
        .as_array()
        .unwrap()
        .iter()
        .find(|deck| deck["name"] == "other.md")
        .unwrap_or_else(|| panic!("other.md row missing after sibling select; body: {body}"));
    assert_eq!(
        "error", other["state"],
        "selecting a healthy sibling must not erase the damaged row: {other}"
    );
    assert_eq!(false, other["reviewable"], "row: {other}");

    // The documented recovery: remove the unreadable document. The strict
    // per-deck open then sees a fresh deck, the select succeeds, and the
    // carried damage for that exact document must drop rather than stick.
    std::fs::remove_file(progress_root(_guard.dir()).join("deck-other.json")).unwrap();
    let recovered = post_json(&base, "/api/select", r#"{"deck":"other.md"}"#);
    assert_eq!(
        200, recovered.status,
        "a removed damaged document unblocks its deck"
    );
    let after_recover = http(&base, "GET", "/api/decks", &[], &[]);
    let body: serde_json::Value = serde_json::from_slice(&after_recover.body).unwrap();
    let other = body["recent"]
        .as_array()
        .unwrap()
        .iter()
        .find(|deck| deck["name"] == "other.md")
        .unwrap_or_else(|| panic!("other.md row missing after recovery; body: {body}"));
    assert_ne!(
        "error", other["state"],
        "carried damage must not outlive its document: {other}"
    );
}

/// The member-path variant of the row-erasure bug: a member session installs
/// that member's single-document store, whose path sits under the workspace
/// store root, and a bare path-prefix cover test would let it stand in for
/// every member row; the boot aggregate never attempted the workspace's
/// documents, so carried damage cannot save the sibling here.
#[test]
fn a_member_sessions_store_does_not_erase_a_damaged_siblings_error_row() {
    let (base, _guard) = spawn_test_server_booted(|dir| {
        write_animals_workspace(dir);
        let progress = dir.join("animals/.alix/progress");
        std::fs::create_dir_all(&progress).unwrap();
        std::fs::write(progress.join("deck-animaltwo.json"), "{ corrupt").unwrap();
    });

    let member_two = |body: &serde_json::Value| {
        body["workspaces"]
            .as_array()
            .unwrap()
            .iter()
            .find(|workspace| workspace["name"] == "animals")
            .unwrap_or_else(|| panic!("animals workspace row; body: {body}"))["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|member| member["name"] == "animals/two.md")
            .unwrap_or_else(|| panic!("two.md member row; body: {body}"))
            .clone()
    };

    let response = http(&base, "GET", "/api/decks", &[], &[]);
    assert_eq!(200, response.status);
    let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    let two = member_two(&body);
    assert_eq!("error", two["state"], "member: {two}");
    assert_eq!(false, two["reviewable"], "member: {two}");

    let selected = post_json(&base, "/api/select", r#"{"deck":"animals/one.md"}"#);
    assert_eq!(
        200, selected.status,
        "the healthy sibling member must start"
    );

    let response = http(&base, "GET", "/api/decks", &[], &[]);
    assert_eq!(200, response.status);
    let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    let two = member_two(&body);
    assert_eq!(
        "error", two["state"],
        "a member session must not erase the damaged sibling's row: {two}"
    );
    assert_eq!(false, two["reviewable"], "member: {two}");
}

/// Damage can arrive while the server runs (a sync tool or editor replaces
/// a document): the next ordinary listing must red the row, exactly like a
/// boot over the same damage, or the row offers a dead select.
#[test]
fn progress_damage_arriving_after_boot_reds_the_row_on_the_next_listing() {
    let (base, _guard) = spawn_test_server_booted(|_| {});

    let row = |body: &serde_json::Value| {
        body["recent"]
            .as_array()
            .unwrap()
            .iter()
            .find(|deck| deck["name"] == "sample.md")
            .unwrap_or_else(|| panic!("sample.md row missing; body: {body}"))
            .clone()
    };

    let before = http(&base, "GET", "/api/decks", &[], &[]);
    assert_eq!(200, before.status);
    let before: serde_json::Value = serde_json::from_slice(&before.body).unwrap();
    assert_ne!("error", row(&before)["state"], "fixture must boot healthy");

    let progress = progress_root(_guard.dir());
    std::fs::create_dir_all(&progress).unwrap();
    std::fs::write(progress.join("deck-sample.json"), "{ corrupt").unwrap();

    let after = http(&base, "GET", "/api/decks", &[], &[]);
    assert_eq!(200, after.status);
    let after: serde_json::Value = serde_json::from_slice(&after.body).unwrap();
    let sample = row(&after);
    assert_eq!(
        "error", sample["state"],
        "post-boot damage must red the row on the next listing: {sample}"
    );
    assert_eq!(false, sample["reviewable"], "row: {sample}");
}

/// The documented recovery contract: repair or remove the damaged document
/// and the row heals on the next listing, with no select (the picker blocks
/// it while red) and no restart.
#[test]
fn removing_a_damaged_document_heals_its_row_on_the_next_listing() {
    let (base, _guard) = spawn_test_server_booted(|dir| {
        std::fs::write(
            dir.join("other.md"),
            "---\nformat-version: 1\nid: \"deck-other\"\n---\n## 1 + 1\n2\n<!-- id: card-o1 -->\n",
        )
        .unwrap();
        let progress = progress_root(dir);
        std::fs::create_dir_all(&progress).unwrap();
        std::fs::write(progress.join("deck-other.json"), "{ corrupt").unwrap();
    });

    let row = |body: &serde_json::Value| {
        body["recent"]
            .as_array()
            .unwrap()
            .iter()
            .find(|deck| deck["name"] == "other.md")
            .unwrap_or_else(|| panic!("other.md row missing; body: {body}"))
            .clone()
    };

    let before = http(&base, "GET", "/api/decks", &[], &[]);
    assert_eq!(200, before.status);
    let before: serde_json::Value = serde_json::from_slice(&before.body).unwrap();
    assert_eq!("error", row(&before)["state"], "fixture must start red");

    std::fs::remove_file(progress_root(_guard.dir()).join("deck-other.json")).unwrap();

    let after = http(&base, "GET", "/api/decks", &[], &[]);
    assert_eq!(200, after.status);
    let after: serde_json::Value = serde_json::from_slice(&after.body).unwrap();
    let other = row(&after);
    assert_ne!(
        "error", other["state"],
        "a removed damaged document must heal on the very next listing: {other}"
    );
    assert_eq!(
        true, other["reviewable"],
        "the healed deck is fresh and reviewable: {other}"
    );
}

#[test]
fn a_foreign_workspaces_damaged_sibling_stays_red_after_selecting_a_healthy_member() {
    let (base, _guard) = spawn_test_server_booted(|dir| {
        write_animals_workspace(dir);
        let progress = dir.join("animals/.alix/progress");
        std::fs::create_dir_all(&progress).unwrap();
        std::fs::write(progress.join("deck-animaltwo.json"), "{ corrupt").unwrap();
    });

    let member = |body: &serde_json::Value, name: &str| {
        body["workspaces"]
            .as_array()
            .unwrap()
            .iter()
            .find(|workspace| workspace["name"] == "animals")
            .unwrap()["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|member| member["name"] == name)
            .unwrap()
            .clone()
    };

    let before = http(&base, "GET", "/api/decks", &[], &[]);
    assert_eq!(200, before.status);
    let before: serde_json::Value = serde_json::from_slice(&before.body).unwrap();
    assert_eq!("error", member(&before, "animals/two.md")["state"]);

    assert_eq!(
        200,
        post_json(&base, "/api/select", r#"{"deck":"animals/one.md"}"#).status
    );

    let after = http(&base, "GET", "/api/decks", &[], &[]);
    assert_eq!(200, after.status);
    let after: serde_json::Value = serde_json::from_slice(&after.body).unwrap();
    let two = member(&after, "animals/two.md");
    assert_eq!(
        "error", two["state"],
        "the workspace sibling health must survive active-store replacement: {two}"
    );
    assert_eq!(false, two["reviewable"], "row: {two}");
}

/// Selecting a workspace member records it in the recent list (loose decks
/// land there by the catalog scan alone, so only a member exercises the
/// recording path), and an unfinished session must record: the writer skips
/// only finished sessions.
#[test]
fn selecting_a_workspace_member_records_it_in_recent() {
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, write_animals_workspace);
    let selected = post_json(&base, "/api/select", r#"{"deck":"animals/one.md"}"#);
    assert_eq!(200, selected.status);

    // Members render under their workspace row, not the recent section, so
    // the observable is the recorded file itself. The listing call is the
    // ordering barrier: the catalog owner processed the select's
    // record-recent command before it answered this list.
    let response = http(&base, "GET", "/api/decks", &[], &[]);
    assert_eq!(200, response.status);
    let recent = std::fs::read_to_string(recent_path(guard.dir())).unwrap_or_default();
    assert!(
        recent.contains("one.md"),
        "an unfinished member session must be recorded in recent; recent.json: {recent}"
    );
}

#[test]
fn browsing_a_workspace_member_leaves_recent_untouched() {
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, write_animals_workspace);
    let browsed = post_json(&base, "/api/browse", r#"{"deck":"animals/one.md"}"#);
    assert_eq!(200, browsed.status, "browse");

    let response = http(&base, "GET", "/api/decks", &[], &[]);
    assert_eq!(200, response.status, "listing barrier");
    let recent = std::fs::read_to_string(recent_path(guard.dir())).unwrap_or_default();
    assert!(
        !recent.contains("one.md"),
        "a browse must not record the deck in recent; recent.json: {recent}"
    );
}

/// `/api/remote/ask`'s 400 guard, both polarities: an empty question is
/// refused whatever the card holds, an all-empty card is refused with a real
/// question, and an empty front with a non-empty back passes (the card is
/// askable). The passing probe matters: a wrongly widened guard turns valid
/// mobile asks into 400s.
#[test]
fn remote_ask_refuses_empty_questions_and_empty_cards_but_not_partial_cards() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let fake = fake_reply(scripts.path(), "fine");
    let (base, _guard) = spawn_full_server(Some(&fake));

    let resp = post_json(
        &base,
        "/api/remote/ask",
        r#"{"card":{"deck_id":"deck-d1","card_id":"card-q1","subject":"sample.md","front":"2 + 2","back":["4"],"at":null},
            "history":[],"question":"   "}"#,
    );
    assert_eq!(400, resp.status, "an empty question must be refused");

    let resp = post_json(
        &base,
        "/api/remote/ask",
        r#"{"card":{"deck_id":"deck-d1","card_id":"card-q1","subject":"sample.md","front":" ","back":[" "],"at":null},
            "history":[],"question":"why?"}"#,
    );
    assert_eq!(400, resp.status, "an all-empty card must be refused");

    let resp = post_json(
        &base,
        "/api/remote/ask",
        r#"{"card":{"deck_id":"deck-d1","card_id":"card-q1","subject":"sample.md","front":" ","back":["4"],"at":null},
            "history":[],"question":"why?"}"#,
    );
    assert_eq!(
        200, resp.status,
        "an empty front with a non-empty back is askable"
    );
}

#[test]
fn remote_card_requires_both_ids_for_ask_draft_and_note() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let fake = fake_reply(scripts.path(), "fine");
    let (base, _guard) = spawn_full_server(Some(&fake));
    let cases = [
        (
            "/api/remote/ask",
            r#"{"card":{"card_id":"card-q1","subject":"sample.md","front":"q","back":["a"],"at":null},"history":[],"question":"why?"}"#,
        ),
        (
            "/api/remote/ask",
            r#"{"card":{"deck_id":"deck-d1","subject":"sample.md","front":"q","back":["a"],"at":null},"history":[],"question":"why?"}"#,
        ),
        (
            "/api/remote/ask/draft",
            r#"{"card":{"card_id":"card-q1","subject":"sample.md","front":"q","back":["a"],"at":null},"history":[{"q":"why?","a":"because"}]}"#,
        ),
        (
            "/api/remote/ask/draft",
            r#"{"card":{"deck_id":"deck-d1","subject":"sample.md","front":"q","back":["a"],"at":null},"history":[{"q":"why?","a":"because"}]}"#,
        ),
        (
            "/api/remote/ask/note",
            r#"{"card":{"card_id":"card-q1","subject":"sample.md","front":"q","back":["a"],"at":null},"history":[{"q":"why?","a":"because"}]}"#,
        ),
        (
            "/api/remote/ask/note",
            r#"{"card":{"deck_id":"deck-d1","subject":"sample.md","front":"q","back":["a"],"at":null},"history":[{"q":"why?","a":"because"}]}"#,
        ),
    ];

    for (path, body) in cases {
        let response = post_json(&base, path, body);
        assert_eq!(400, response.status, "path={path}, body={body}");
    }
}

#[test]
fn a_missing_remote_deck_reports_card_only_true_for_every_result_shape() {
    let _lock = exec_lock();
    let assert_true = |body: &serde_json::Value, phase: &str| {
        assert_eq!(Some(true), body["card_only"].as_bool(), "{phase}: {body}");
    };

    {
        let scripts = TempDir::new().unwrap();
        let (fake, prompt_path) =
            fake_reply_capturing_prompt(scripts.path(), "## drafted?\nanswer\n");
        let (base, _guard) = spawn_full_server(Some(&fake));

        let response = http(&base, "GET", "/api/remote/ask", &[], &[]);
        let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
        assert_eq!(Some(false), body["card_only"].as_bool(), "idle: {body}");

        let response = post_json(
            &base,
            "/api/remote/ask",
            r#"{"card":{"deck_id":"deck-d1","card_id":"card-q1","subject":"sample.md","front":"q","back":["a"],"at":null},"history":[],"question":"why?"}"#,
        );
        let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
        assert_true(&body, "question thinking");
        let body = poll_until(&base, "/api/remote/ask", |body| {
            !body["thinking"].as_bool().unwrap()
        });
        assert_true(&body, "answer");
        let prompt = std::fs::read_to_string(&prompt_path).unwrap();
        assert!(prompt.contains("Front: q"), "prompt: {prompt}");
        assert!(prompt.contains("Answer:\na"), "prompt: {prompt}");

        let response = post_json(
            &base,
            "/api/remote/ask/draft",
            r#"{"card":{"deck_id":"deck-d1","card_id":"card-q1","subject":"sample.md","front":"q","back":["a"],"at":null},"history":[{"q":"why?","a":"because"}]}"#,
        );
        let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
        assert_true(&body, "draft thinking");
        let body = poll_until(&base, "/api/remote/ask", |body| {
            !body["thinking"].as_bool().unwrap()
        });
        assert_true(&body, "draft");

        let response = post_json(
            &base,
            "/api/remote/ask/note",
            r#"{"card":{"deck_id":"deck-d1","card_id":"card-q1","subject":"sample.md","front":"q","back":["a"],"at":null},"history":[{"q":"why?","a":"because"}]}"#,
        );
        let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
        assert_true(&body, "note thinking");
        let body = poll_until(&base, "/api/remote/ask", |body| {
            !body["thinking"].as_bool().unwrap()
        });
        assert_true(&body, "note");
    }

    {
        let scripts = TempDir::new().unwrap();
        let fake = fake_reply(scripts.path(), "unused");
        std::fs::write(
            &fake,
            "#!/bin/sh\nPATH=/usr/bin:/bin\ncat >/dev/null\nexit 1\n",
        )
        .unwrap();
        let (base, _guard) = spawn_full_server(Some(&fake));
        let response = post_json(
            &base,
            "/api/remote/ask",
            r#"{"card":{"deck_id":"deck-d1","card_id":"card-q1","subject":"sample.md","front":"q","back":["a"],"at":null},"history":[],"question":"why?"}"#,
        );
        let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
        assert_true(&body, "error thinking");
        let body = poll_until(&base, "/api/remote/ask", |body| {
            !body["thinking"].as_bool().unwrap()
        });
        assert_true(&body, "error");
        assert!(body["error"].is_string(), "body: {body}");
    }
}

#[test]
fn a_grounded_remote_card_uses_the_server_copy_for_questions_drafts_and_notes() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let (fake, prompt_path) =
        fake_reply_capturing_prompt(scripts.path(), "## drafted front\ndrafted back\n");
    let (base, _guard) = spawn_full_server(Some(&fake));

    let question = post_json(
        &base,
        "/api/remote/ask",
        r#"{"card":{"deck_id":"deck-sample","card_id":"card-s1","subject":"phone.md","front":"phone fallback front","back":["phone fallback back"],"at":null},"history":[],"question":"why?"}"#,
    );
    let body: serde_json::Value = serde_json::from_slice(&question.body).unwrap();
    assert_eq!(Some(false), body["card_only"].as_bool(), "{body}");
    poll_until(&base, "/api/remote/ask", |body| {
        !body["thinking"].as_bool().unwrap()
    });
    let prompt = std::fs::read_to_string(&prompt_path).unwrap();
    assert!(prompt.contains("2 + 2"), "prompt: {prompt}");
    assert!(!prompt.contains("phone fallback front"), "prompt: {prompt}");

    let draft = post_json(
        &base,
        "/api/remote/ask/draft",
        r#"{"card":{"deck_id":"deck-sample","card_id":"card-s1","subject":"phone.md","front":"phone fallback front","back":["phone fallback back"],"at":null},"history":[{"q":"why?","a":"because"}]}"#,
    );
    let body: serde_json::Value = serde_json::from_slice(&draft.body).unwrap();
    assert_eq!(Some(false), body["card_only"].as_bool(), "{body}");
    poll_until(&base, "/api/remote/ask", |body| {
        !body["thinking"].as_bool().unwrap()
    });
    let prompt = std::fs::read_to_string(&prompt_path).unwrap();
    assert!(prompt.contains("2 + 2"), "prompt: {prompt}");
    assert!(!prompt.contains("phone fallback front"), "prompt: {prompt}");

    let note = post_json(
        &base,
        "/api/remote/ask/note",
        r#"{"card":{"deck_id":"deck-sample","card_id":"card-s1","subject":"phone.md","front":"phone fallback front","back":["phone fallback back"],"at":null},"history":[{"q":"why?","a":"because"}]}"#,
    );
    let body: serde_json::Value = serde_json::from_slice(&note.body).unwrap();
    assert_eq!(Some(false), body["card_only"].as_bool(), "{body}");
    poll_until(&base, "/api/remote/ask", |body| {
        !body["thinking"].as_bool().unwrap()
    });
    let prompt = std::fs::read_to_string(&prompt_path).unwrap();
    assert!(prompt.contains("2 + 2"), "prompt: {prompt}");
    assert!(!prompt.contains("phone fallback front"), "prompt: {prompt}");
}

#[test]
fn a_grounded_remote_note_lands_in_the_desktop_sidecar_and_a_card_only_one_writes_nothing() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let fake = fake_reply(scripts.path(), "first insight\nsecond insight\n");
    let (base, guard) = spawn_full_server(Some(&fake));
    let sidecar = alix::personal::sidecar_path(&guard.dir().join("sample.md"));
    let note_request = |deck_id: &str, card_id: &str| {
        format!(
            r#"{{"card":{{"deck_id":"{deck_id}","card_id":"{card_id}","subject":"phone.md","front":"phone fallback front","back":["phone fallback back"],"at":null}},"history":[{{"q":"why?","a":"because"}}]}}"#
        )
    };
    let lines = serde_json::json!(["first insight", "second insight"]);

    let response = post_json(
        &base,
        "/api/remote/ask/note",
        &note_request("deck-d1", "card-q1"),
    );
    let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    assert_eq!(Some(true), body["card_only"].as_bool(), "card-only: {body}");
    let body = poll_until(&base, "/api/remote/ask", |body| {
        !body["thinking"].as_bool().unwrap()
    });
    assert_eq!(
        lines, body["note"],
        "card-only still hands the lines back: {body}"
    );
    assert!(
        !sidecar.exists(),
        "card-only: no desktop sidecar at {}",
        sidecar.display()
    );

    let response = post_json(
        &base,
        "/api/remote/ask/note",
        &note_request("deck-sample", "card-s1"),
    );
    let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    assert_eq!(Some(false), body["card_only"].as_bool(), "grounded: {body}");
    let body = poll_until(&base, "/api/remote/ask", |body| {
        !body["thinking"].as_bool().unwrap()
    });
    assert_eq!(lines, body["note"], "grounded hands the lines back: {body}");
    assert_eq!(serde_json::Value::Null, body["error"], "grounded: {body}");
    let text = std::fs::read_to_string(&sidecar)
        .unwrap_or_else(|e| panic!("grounded: {} unreadable: {e}", sidecar.display()));
    assert!(
        text.contains("<!-- note: card-s1 -->\n> [!NOTE]\n> first insight\n> second insight\n"),
        "grounded: the sidecar holds the note addressed to the card:\n{text}"
    );
}

#[test]
fn a_phone_drafted_card_is_minted_in_the_desktop_sidecar_and_handed_back_with_its_id() {
    let (base, guard) = spawn_full_server(None);
    let sidecar = alix::personal::sidecar_path(&guard.dir().join("sample.md"));
    let _ = sync_root_id(&base);
    let decks_before = snapshot_dir(guard.dir());

    let response = post_json(
        &base,
        "/api/remote/ask/card",
        r#"{"deck_id":"deck-nope","card_id":"card-s1","front":"capital of spain?","back":["Madrid"]}"#,
    );
    assert_eq!(
        404, response.status,
        "an unserved deck: {:?}",
        response.body
    );
    assert!(
        decks_before == snapshot_dir(guard.dir()),
        "an unserved deck writes nothing under the decks dir"
    );

    let response = post_json(
        &base,
        "/api/remote/ask/card",
        r#"{"deck_id":"deck-sample","card_id":"card-s1","front":" capital of spain? ","back":["Madrid",""]}"#,
    );
    assert_eq!(200, response.status, "body: {:?}", response.body);
    let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    let id = body["id"].as_str().expect("an id").to_string();
    let block = body["block"].as_str().expect("a block").to_string();
    assert_eq!(
        format!("## capital of spain?\nMadrid\n<!-- topic: deck-sample -->\n<!-- id: {id} -->\n"),
        block,
        "the block is the trimmed card bound to the named card's topic and stamped with the id"
    );
    let text = std::fs::read_to_string(&sidecar)
        .unwrap_or_else(|e| panic!("{} unreadable: {e}", sidecar.display()));
    assert!(
        text.ends_with(&block),
        "the desktop sidecar ends with that exact block:\n{text}"
    );
    let minted = alix::parser::parse_sidecar("deck-sample", &block).unwrap();
    assert_eq!(
        vec![Some(id.clone())],
        minted
            .cards
            .iter()
            .map(|parsed| parsed.card.id())
            .collect::<Vec<_>>(),
        "the block parses to one card under the returned id"
    );

    let response = post_json(
        &base,
        "/api/remote/ask/card",
        r#"{"deck_id":"deck-sample","card_id":"card-s1","front":"capital of spain?","back":["Madrid"]}"#,
    );
    assert_eq!(
        200, response.status,
        "an identical retry (its reply was lost) gets the kept card"
    );
    let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    assert_eq!(
        (Some(id.as_str()), Some(block.as_str())),
        (body["id"].as_str(), body["block"].as_str()),
        "the retry hands back the kept id and block"
    );
    assert_eq!(
        text,
        std::fs::read_to_string(&sidecar).unwrap(),
        "the identical retry appended nothing"
    );
    let response = post_json(
        &base,
        "/api/remote/ask/card",
        r#"{"deck_id":"deck-sample","card_id":"card-s1","front":"capital of **spain**?","back":["Madrid"]}"#,
    );
    assert_eq!(
        422, response.status,
        "the same content in different text is still a refused duplicate"
    );
    let response = post_json(
        &base,
        "/api/remote/ask/card",
        r#"{"deck_id":"deck-sample","card_id":"card-s1","front":"2 + 2","back":["4"]}"#,
    );
    assert_eq!(
        422, response.status,
        "content the authored deck holds is refused"
    );
    let response = post_json(
        &base,
        "/api/remote/ask/card",
        r#"{"deck_id":"deck-sample","card_id":"card-s1","front":"","back":["x"]}"#,
    );
    assert_eq!(422, response.status, "an empty front is malformed");
    assert_eq!(
        text,
        std::fs::read_to_string(&sidecar).unwrap(),
        "no refusal touched the sidecar"
    );
}

#[test]
fn a_remote_tutor_draft_binds_to_the_topic_of_the_named_card() {
    let (base, guard) = spawn_full_server_fixture(
        None,
        |dir| {
            std::fs::write(
                dir.join("topics.md"),
                "---\nformat-version: 1\nid: \"deck-topics\"\n---\n\
                 # A\n<!-- id: topic-a -->\n\n## qa\na\n<!-- id: card-qa -->\n\n\
                 # B\n<!-- id: topic-b -->\n\n## qb\nb\n<!-- id: card-qb -->\n",
            )
            .unwrap();
            std::fs::write(
                dir.join("dup.md"),
                "---\nformat-version: 1\nid: \"deck-dup\"\n---\n\
                 # A\n<!-- id: topic-d -->\n\n## qd\nd\n<!-- id: card-qd -->\n\n\
                 # B\n<!-- id: topic-d -->\n\n## qe\ne\n<!-- id: card-qe -->\n",
            )
            .unwrap();
        },
        |_opts| {},
    );
    let _ = sync_root_id(&base);
    let sidecar = alix::personal::sidecar_path(&guard.dir().join("topics.md"));

    let response = post_json(
        &base,
        "/api/remote/ask/card",
        r#"{"deck_id":"deck-topics","card_id":"card-nope","front":"new?","back":["yes"]}"#,
    );
    assert_eq!(400, response.status, "unknown card: {:?}", response.body);
    assert!(
        String::from_utf8_lossy(&response.body).contains("card `card-nope`"),
        "unknown card: the message names the id: {:?}",
        response.body
    );
    assert!(!sidecar.exists(), "unknown card: nothing written");

    let response = post_json(
        &base,
        "/api/remote/ask/card",
        r#"{"deck_id":"deck-topics","card_id":"card-qb","front":"new?","back":["yes"]}"#,
    );
    assert_eq!(200, response.status, "named card: {:?}", response.body);
    let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    let block = body["block"].as_str().expect("named card: a block");
    assert!(
        block.contains("<!-- topic: topic-b -->\n"),
        "named card: the draft binds to card-qb's topic: {block}"
    );

    let response = post_json(
        &base,
        "/api/remote/ask/card",
        r#"{"deck_id":"deck-dup","card_id":"card-qe","front":"new?","back":["yes"]}"#,
    );
    assert_eq!(
        422, response.status,
        "duplicated topic id: {:?}",
        response.body
    );
}

#[test]
fn a_grounded_remote_question_uses_all_notes_and_the_allowed_source_root() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let (fake, prompt_path, cwd_path) =
        fake_reply_capturing_prompt_and_cwd(scripts.path(), "## drafted front\ndrafted back\n");
    let (base, guard) =
        spawn_full_server_fixture(Some(&fake), add_grounded_tutor_fixture, |opts| {
            opts.cfg.ask.source_access = true
        });
    let card = r#"{"deck_id":"deck-grounded","card_id":"card-grounded","subject":"phone.md","front":"phone front","back":["phone back"],"at":null}"#;

    let response = post_json(
        &base,
        "/api/remote/ask",
        &format!(r#"{{"card":{card},"history":[],"question":"why?"}}"#),
    );
    let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    assert_eq!(Some(false), body["card_only"].as_bool(), "{body}");
    poll_until(&base, "/api/remote/ask", |body| {
        !body["thinking"].as_bool().unwrap()
    });
    let prompt = std::fs::read_to_string(&prompt_path).unwrap();
    assert!(
        prompt.contains("authored note sentinel"),
        "prompt: {prompt}"
    );
    assert!(
        prompt.contains("augmentation note sentinel"),
        "prompt: {prompt}"
    );
    assert!(
        prompt.contains("personal sidecar note sentinel"),
        "prompt: {prompt}"
    );
    assert_eq!(
        guard.dir.path().canonicalize().unwrap(),
        PathBuf::from(std::fs::read_to_string(&cwd_path).unwrap().trim())
            .canonicalize()
            .unwrap()
    );

    for endpoint in ["/api/remote/ask/draft", "/api/remote/ask/note"] {
        let response = post_json(
            &base,
            endpoint,
            &format!(r#"{{"card":{card},"history":[{{"q":"why?","a":"because"}}]}}"#),
        );
        let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
        assert_eq!(Some(false), body["card_only"].as_bool(), "{body}");
        poll_until(&base, "/api/remote/ask", |body| {
            !body["thinking"].as_bool().unwrap()
        });
        let prompt = std::fs::read_to_string(&prompt_path).unwrap();
        assert!(
            prompt.contains("authored note sentinel"),
            "prompt: {prompt}"
        );
        assert!(
            prompt.contains("augmentation note sentinel"),
            "prompt: {prompt}"
        );
        assert!(
            prompt.contains("personal sidecar note sentinel"),
            "prompt: {prompt}"
        );
    }
}

#[test]
fn source_access_off_keeps_grounded_notes_without_rooting_the_remote_job() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let (fake, prompt_path, cwd_path) = fake_reply_capturing_prompt_and_cwd(scripts.path(), "fine");
    let (base, guard) =
        spawn_full_server_fixture(Some(&fake), add_grounded_tutor_fixture, |opts| {
            opts.cfg.ask.source_access = false
        });
    let response = post_json(
        &base,
        "/api/remote/ask",
        r#"{"card":{"deck_id":"deck-grounded","card_id":"card-grounded","subject":"phone.md","front":"phone front","back":["phone back"],"at":null},"history":[],"question":"why?"}"#,
    );
    assert_eq!(200, response.status);
    poll_until(&base, "/api/remote/ask", |body| {
        !body["thinking"].as_bool().unwrap()
    });
    let prompt = std::fs::read_to_string(&prompt_path).unwrap();
    assert!(
        prompt.contains("authored note sentinel"),
        "prompt: {prompt}"
    );
    assert!(
        prompt.contains("augmentation note sentinel"),
        "prompt: {prompt}"
    );
    assert!(
        prompt.contains("personal sidecar note sentinel"),
        "prompt: {prompt}"
    );
    let cwd = PathBuf::from(std::fs::read_to_string(&cwd_path).unwrap().trim());
    assert_ne!(
        guard.dir.path().canonicalize().unwrap(),
        cwd.canonicalize().unwrap(),
        "source_access off must not root the helper in the deck source"
    );
}

#[test]
fn frozen_remote_grounding_without_a_live_root_reports_the_desktop_warning() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let (fake, prompt_path) = fake_reply_capturing_prompt(scripts.path(), "fine");
    let (base, _guard) = spawn_full_server_fixture(Some(&fake), add_frozen_tutor_fixture, |opts| {
        opts.cfg.ask.source_access = true
    });
    let response = post_json(
        &base,
        "/api/remote/ask",
        r#"{"card":{"deck_id":"deck-frozen","card_id":"card-frozen","subject":"phone.md","front":"phone front","back":["phone back"],"at":null},"history":[],"question":"why?"}"#,
    );
    let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    assert_eq!(Some(false), body["card_only"].as_bool(), "{body}");
    assert_eq!(
        Some(alix::ask::FROZEN_ONLY_WARNING),
        body["status"].as_str(),
        "{body}"
    );
    let body = poll_until(&base, "/api/remote/ask", |body| {
        !body["thinking"].as_bool().unwrap()
    });
    assert_eq!(
        Some(alix::ask::FROZEN_ONLY_WARNING),
        body["status"].as_str(),
        "{body}"
    );
    let prompt = std::fs::read_to_string(&prompt_path).unwrap();
    assert!(
        prompt.contains("fn frozen_sentinel() {}"),
        "prompt: {prompt}"
    );
}

#[test]
fn ambiguous_decks_and_absent_cards_use_only_the_request_card() {
    let _lock = exec_lock();

    {
        let scripts = TempDir::new().unwrap();
        let (fake, prompt_path) = fake_reply_capturing_prompt(scripts.path(), "fine");
        let (base, _guard) = spawn_full_server_fixture(
            Some(&fake),
            |dir| {
                for name in ["ambiguous-one.md", "ambiguous-two.md"] {
                    std::fs::write(
                        dir.join(name),
                        "---\nformat-version: 1\nid: \"deck-ambiguous\"\n---\n\
                         ## server front\nserver back\n<!-- id: card-server -->\n",
                    )
                    .unwrap();
                }
            },
            |_| {},
        );
        let response = post_json(
            &base,
            "/api/remote/ask",
            r#"{"card":{"deck_id":"deck-ambiguous","card_id":"card-server","subject":"phone.md","front":"ambiguous fallback front","back":["ambiguous fallback back"],"at":null},"history":[],"question":"why?"}"#,
        );
        let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
        assert_eq!(Some(true), body["card_only"].as_bool(), "{body}");
        poll_until(&base, "/api/remote/ask", |body| {
            !body["thinking"].as_bool().unwrap()
        });
        let prompt = std::fs::read_to_string(&prompt_path).unwrap();
        assert!(
            prompt.contains("ambiguous fallback front"),
            "prompt: {prompt}"
        );
        assert!(!prompt.contains("server front"), "prompt: {prompt}");
    }

    {
        let scripts = TempDir::new().unwrap();
        let (fake, prompt_path) = fake_reply_capturing_prompt(scripts.path(), "fine");
        let (base, _guard) = spawn_full_server(Some(&fake));
        let response = post_json(
            &base,
            "/api/remote/ask",
            r#"{"card":{"deck_id":"deck-sample","card_id":"card-absent","subject":"phone.md","front":"absent fallback front","back":["absent fallback back"],"at":null},"history":[],"question":"why?"}"#,
        );
        let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
        assert_eq!(Some(true), body["card_only"].as_bool(), "{body}");
        poll_until(&base, "/api/remote/ask", |body| {
            !body["thinking"].as_bool().unwrap()
        });
        let prompt = std::fs::read_to_string(&prompt_path).unwrap();
        assert!(prompt.contains("absent fallback front"), "prompt: {prompt}");
        assert!(!prompt.contains("2 + 2"), "prompt: {prompt}");
    }
}

#[test]
fn an_unreadable_indexed_deck_uses_only_the_request_card() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let (fake, prompt_path) = fake_reply_capturing_prompt(scripts.path(), "fine");
    let (base, guard) = spawn_full_server(Some(&fake));
    let grounded = post_json(
        &base,
        "/api/remote/ask",
        r#"{"card":{"deck_id":"deck-sample","card_id":"card-s1","subject":"phone.md","front":"first fallback","back":["first fallback"],"at":null},"history":[],"question":"why?"}"#,
    );
    assert_eq!(200, grounded.status);
    poll_until(&base, "/api/remote/ask", |body| {
        !body["thinking"].as_bool().unwrap()
    });

    let path = guard.dir().join("sample.md");
    let original = std::fs::metadata(&path).unwrap().permissions();
    let mut unreadable = original.clone();
    unreadable.set_mode(0o000);
    std::fs::set_permissions(&path, unreadable).unwrap();
    let response = post_json(
        &base,
        "/api/remote/ask",
        r#"{"card":{"deck_id":"deck-sample","card_id":"card-s1","subject":"phone.md","front":"unreadable fallback front","back":["unreadable fallback back"],"at":null},"history":[],"question":"why?"}"#,
    );
    std::fs::set_permissions(&path, original).unwrap();
    let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    assert_eq!(Some(true), body["card_only"].as_bool(), "{body}");
    poll_until(&base, "/api/remote/ask", |body| {
        !body["thinking"].as_bool().unwrap()
    });
    let prompt = std::fs::read_to_string(&prompt_path).unwrap();
    assert!(
        prompt.contains("unreadable fallback front"),
        "prompt: {prompt}"
    );
    assert!(!prompt.contains("2 + 2"), "prompt: {prompt}");
}

#[test]
fn an_exact_reversed_card_id_resolves_to_the_server_reversed_half() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let (fake, prompt_path) = fake_reply_capturing_prompt(scripts.path(), "fine");
    let (base, _guard) = spawn_full_server_fixture(
        Some(&fake),
        |dir| {
            std::fs::write(
                dir.join("reverse.md"),
                "---\nformat-version: 1\nid: \"deck-reverse\"\ndirection: both\n---\n\
                 ## server forward front\nserver forward back\n<!-- id: card-reverse -->\n",
            )
            .unwrap();
        },
        |_| {},
    );
    let response = post_json(
        &base,
        "/api/remote/ask",
        r#"{"card":{"deck_id":"deck-reverse","card_id":"card-reverse-r","subject":"phone.md","front":"phone front","back":["phone back"],"at":null},"history":[],"question":"why?"}"#,
    );
    let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    assert_eq!(Some(false), body["card_only"].as_bool(), "{body}");
    poll_until(&base, "/api/remote/ask", |body| {
        !body["thinking"].as_bool().unwrap()
    });
    let prompt = std::fs::read_to_string(&prompt_path).unwrap();
    assert!(
        prompt.contains("Front: server forward back"),
        "prompt: {prompt}"
    );
    assert!(
        prompt.contains("Answer:\nserver forward front"),
        "prompt: {prompt}"
    );
    assert!(!prompt.contains("phone front"), "prompt: {prompt}");
}

#[test]
fn a_remote_question_uses_the_servers_kids_audience() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let (fake, prompt_path) = fake_reply_capturing_prompt(scripts.path(), "fine");
    let (base, _guard) =
        spawn_full_server_fixture(Some(&fake), |_| {}, |opts| opts.audience = Audience::Kids);
    let response = post_json(
        &base,
        "/api/remote/ask",
        r#"{"card":{"deck_id":"deck-sample","card_id":"card-s1","subject":"phone.md","front":"phone front","back":["phone back"],"at":null},"history":[],"question":"why?"}"#,
    );
    assert_eq!(200, response.status);
    poll_until(&base, "/api/remote/ask", |body| {
        !body["thinking"].as_bool().unwrap()
    });
    let prompt = std::fs::read_to_string(&prompt_path).unwrap();
    assert!(
        prompt.contains("You are a kind helper for a kid around 10 years old"),
        "prompt: {prompt}"
    );
    assert!(
        !prompt.contains("You are a concise tutor"),
        "prompt: {prompt}"
    );
}

/// The request-body caps are generous by design (256 KiB): a body of a few
/// kilobytes must pass both cap gates and be served on its merits. This is
/// the under-cap direction the oversize tests cannot see.
#[test]
fn the_body_caps_admit_a_kilobytes_scale_body_on_both_route_families() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let fake = fake_reply(scripts.path(), "fine");
    let (base, _guard) = spawn_full_server(Some(&fake));
    let pad = "x".repeat(8 * 1024);

    // json_body family (MAX_JSON_BODY): a parsed-but-mismatched choose is
    // 409, a cap-rejected body 400, so the status discriminates the cap.
    assert_eq!(
        200,
        post_json(&base, "/api/select", r#"{"deck":"sample.md"}"#).status
    );
    let state = http(&base, "GET", "/api/state", &[], &[]);
    let state: serde_json::Value = serde_json::from_slice(&state.body).unwrap();
    let revision = state["study_revision"].as_u64().unwrap_or(0).to_string();
    let choose = format!(r#"{{"index":0,"card":"card-{pad}"}}"#);
    let resp = http(
        &base,
        "POST",
        "/api/choose",
        &[
            ("Content-Type", "application/json"),
            ("X-Alix-Study-Revision", &revision),
        ],
        choose.as_bytes(),
    );
    assert_eq!(
        409, resp.status,
        "an 8 KiB choose body must reach the card-identity check, not die at the cap"
    );

    // remote family (MAX_REMOTE_BODY): a long client-supplied card.
    let body = format!(
        r#"{{"card":{{"deck_id":"deck-d1","card_id":"card-q1","subject":"sample.md","front":" ","back":["4 {pad}"],"at":null}},"history":[],"question":"why?"}}"#
    );
    assert_eq!(
        200,
        post_json(&base, "/api/remote/ask", &body).status,
        "an 8 KiB remote body sits far under the 256 KiB cap"
    );
}

#[test]
fn get_api_decks_returns_200_with_the_fixture_deck_in_the_catalog() {
    let (base, _guard) = spawn_test_server();

    let resp = http(&base, "GET", "/api/decks", &[], &[]);

    assert_eq!(200, resp.status);
    assert_eq!(
        Some("application/json; charset=utf-8"),
        resp.header("Content-Type")
    );
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    // A loose deck (not in a workspace/folder) always lands in `recent` —
    // see `deck_catalog` in `src/serve/catalog.rs`.
    let recent = body["recent"].as_array().expect("recent is an array");
    assert!(
        recent.iter().any(|d| d["name"] == "sample.md"),
        "body: {body}"
    );
}

// ── Decks catalog: workspace rows vs. deck rows ──────────────────────────
//
// `spawn_test_server`'s fixture is a single loose deck — no workspace
// anywhere — so none of these tests can use it. `write_animals_workspace`
// adds a real workspace (an `alix.toml` manifest + two member decks)
// alongside `sample.md` via `spawn_test_server_fixture`, so `/api/decks`
// actually has a group row to exercise.

/// Writes a workspace `animals/` (with `alix.toml`, so it registers as
/// `is_workspace` — see `workspace::is_workspace`) holding two tiny member
/// decks, into the fixture's decks dir.
fn write_animals_workspace(dir: &Path) {
    let ws = dir.join("animals");
    let members = ws.join("decks");
    std::fs::create_dir_all(&members).unwrap();
    std::fs::write(ws.join("alix.toml"), "title = \"Animals\"\n").unwrap();
    std::fs::write(
        members.join("one.md"),
        "---\nformat-version: 1\nid: \"deck-animalone\"\n---\n## q1\na1\n<!-- id: card-aq1 -->\n",
    )
    .unwrap();
    std::fs::write(
        members.join("two.md"),
        "---\nformat-version: 1\nid: \"deck-animaltwo\"\n---\n## q2\na2\n<!-- id: card-aq2 -->\n",
    )
    .unwrap();
}

#[test]
fn get_api_decks_lists_a_workspace_with_its_member_decks() {
    let (base, _guard) = spawn_test_server_fixture(TEST_TOKEN, write_animals_workspace);

    let resp = http(&base, "GET", "/api/decks", &[], &[]);

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    let workspaces = body["workspaces"]
        .as_array()
        .expect("workspaces is an array");
    let animals = workspaces
        .iter()
        .find(|w| w["name"] == "animals")
        .unwrap_or_else(|| panic!("no `animals` workspace row: body: {body}"));
    assert_eq!(true, animals["is_workspace"], "row: {animals}");
    let members = animals["members"].as_array().expect("members is an array");
    assert!(!members.is_empty(), "row: {animals}");
    for m in members {
        assert!(
            m["name"].as_str().is_some_and(|n| !n.is_empty()),
            "a member has an empty name: {m}"
        );
    }
}

// ── Decks catalog: the deck cache ────────────────────────────────────────

/// A one-card deck whose H1 title is what `/api/decks` serves as the row's
/// `label`, the field that proves whether the file was (re-)parsed.
const TITLED_DECK: &str = "---\nformat-version: 1\nid: \"deck-titled\"\ntitle: Original Title\n---\n## q\na\n<!-- id: card-ti1 -->\n";

fn write_titled_deck(dir: &Path) {
    std::fs::write(dir.join("titled.md"), TITLED_DECK).unwrap();
}

fn titled_row(base: &str) -> Option<serde_json::Value> {
    let resp = http(base, "GET", "/api/decks", &[], &[]);
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    body["recent"]
        .as_array()
        .expect("recent is an array")
        .iter()
        .find(|d| d["name"] == "titled.md")
        .cloned()
}

#[test]
fn an_unchanged_deck_is_served_from_cache_not_reparsed() {
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, write_titled_deck);
    let row = titled_row(&base).expect("titled.md lists before the overwrite");
    assert_eq!("Original Title", row["label"], "row: {row}");

    // Same-length garbage under the original mtime: (mtime, size) match the
    // cached entry, so a correct cache must serve the old parse, while a
    // re-read would find no title and no cards (the row would degrade or
    // vanish from the listing).
    let path = guard.dir().join("titled.md");
    let meta = std::fs::metadata(&path).unwrap();
    let (mtime, size) = (meta.modified().unwrap(), meta.len());
    std::fs::write(&path, vec![b'z'; size as usize]).unwrap();
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(mtime).unwrap();
    drop(file);
    let meta = std::fs::metadata(&path).unwrap();
    assert_eq!(size, meta.len(), "the garbage must keep the byte length");
    assert_eq!(
        mtime,
        meta.modified().unwrap(),
        "the original mtime must be restored exactly"
    );

    let row = titled_row(&base)
        .expect("an unchanged (mtime, size) must be served from cache, not re-read");
    assert_eq!("Original Title", row["label"], "row: {row}");
}

#[test]
fn a_changed_deck_is_reparsed_on_the_next_listing() {
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, write_titled_deck);
    let row = titled_row(&base).expect("titled.md lists initially");
    assert_eq!("Original Title", row["label"], "row: {row}");

    // A longer rewrite changes the size, which dodges mtime granularity.
    std::fs::write(
        guard.dir().join("titled.md"),
        "---\nformat-version: 1\nid: \"deck-titled\"\ntitle: A Renamed Title Longer Than Before\n---\n## q\na\n<!-- id: card-ti1 -->\n",
    )
    .unwrap();
    std::fs::write(
        guard.dir().join("fresh.md"),
        "---\nformat-version: 1\nid: \"deck-fresh\"\n---\n## new q\nb\n<!-- id: card-fr1 -->\n",
    )
    .unwrap();

    let row = titled_row(&base).expect("titled.md still lists after the rewrite");
    assert_eq!(
        "A Renamed Title Longer Than Before", row["label"],
        "row: {row}"
    );
    let resp = http(&base, "GET", "/api/decks", &[], &[]);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert!(
        body["recent"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["name"] == "fresh.md"),
        "a brand-new file must appear (the readdir stays fresh): body: {body}"
    );
}

/// The invariant real clients depend on: every member `name` `/api/decks`
/// reports must actually select (200, a review `StateDto`). This drives the
/// real server end to end — the real name resolution (`resolve_row`,
/// `src/serve/catalog.rs`) over qualified `<workspace>/<file>` keys, then the
/// real `assemble::select` for each member's `/api/select` — not a stub; the
/// companion unit test for the folder-bail itself is
/// `select_rejects_a_folder_of_decks` in `src/assemble.rs`.
#[test]
fn every_member_deck_name_from_api_decks_is_selectable() {
    let (base, _guard) = spawn_test_server_fixture(TEST_TOKEN, write_animals_workspace);

    let decks_resp = http(&base, "GET", "/api/decks", &[], &[]);
    let body: serde_json::Value = serde_json::from_slice(&decks_resp.body).unwrap();
    let animals = body["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["name"] == "animals")
        .unwrap_or_else(|| panic!("no `animals` workspace row: body: {body}"));
    let members = animals["members"].as_array().unwrap();
    assert!(!members.is_empty(), "row: {animals}");

    for m in members {
        let name = m["name"].as_str().expect("member name is a string");
        assert_eq!(
            true, m["selectable"],
            "member {name:?} should report selectable: true — row: {m}"
        );
        let req = serde_json::json!({ "deck": name }).to_string();
        let resp = post_json(&base, "/api/select", &req);
        assert_eq!(
            200,
            resp.status,
            "selecting member {name:?} failed: {}",
            String::from_utf8_lossy(&resp.body)
        );
        let sel: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(
            "review", sel["kind"],
            "member {name:?} did not select into a review session: {sel}"
        );
    }
}

/// A workspace row's `name` (`"animals"`) is a *resolution* key — valid for
/// `/api/reset` — but a review session is exactly one deck file, so
/// `/api/select` rejects a group row. The authoritative rule and its error
/// message live in `assemble::select` and are unit-tested there
/// (`select_rejects_a_folder_of_decks`); this test only pins the
/// client-visible status code — `/api/select` runs the real classifier,
/// so the 400 here comes from `select`'s own "is a folder" bail.
#[test]
fn a_workspace_row_name_is_not_selectable() {
    let (base, _guard) = spawn_test_server_fixture(TEST_TOKEN, write_animals_workspace);

    let decks_resp = http(&base, "GET", "/api/decks", &[], &[]);
    let body: serde_json::Value = serde_json::from_slice(&decks_resp.body).unwrap();
    let animals = body["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["name"] == "animals")
        .unwrap_or_else(|| panic!("no `animals` workspace row: body: {body}"));
    assert_eq!(
        false, animals["selectable"],
        "a workspace row must report selectable: false — row: {animals}"
    );

    let resp = post_json(&base, "/api/select", r#"{"deck":"animals"}"#);

    assert_eq!(400, resp.status);
}

/// The store-scoping policy `assemble::store_for` implements, end to end: a
/// workspace member's grade lands in the workspace's own progress document,
/// not the served instance's state root, through the real precedence
/// (`run_review` → `cfg.instance_store` → `assemble::store_for`).
#[test]
fn grading_a_workspace_member_writes_the_workspace_store_not_the_instance_store() {
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, write_animals_workspace);
    let ws_store =
        alix::state::UserFiles::new(guard.dir().join("animals")).progress_for("deck-animalone");
    assert!(!ws_store.exists(), "no review has happened yet");

    let decks_resp = http(&base, "GET", "/api/decks", &[], &[]);
    let body: serde_json::Value = serde_json::from_slice(&decks_resp.body).unwrap();
    let animals = body["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["name"] == "animals")
        .unwrap_or_else(|| panic!("no `animals` workspace row: body: {body}"));
    let member = animals["members"][0]["name"]
        .as_str()
        .expect("member name is a string");

    let select_req = serde_json::json!({ "deck": member }).to_string();
    let resp = post_json(&base, "/api/select", &select_req);
    assert_eq!(200, resp.status, "select {member:?} failed");

    let resp = post_gated(&base, "/api/grade", r#"{"grade":"passed"}"#);
    assert_eq!(200, resp.status);

    assert!(
        ws_store.exists(),
        "the workspace's own progress document must receive the grade write"
    );
    assert!(
        !alix::state::UserFiles::new(state_root(guard.dir()))
            .progress_for("deck-sample")
            .exists(),
        "the instance state root must not receive a workspace member's progress"
    );
}

#[test]
fn post_api_select_returns_a_review_state_for_the_fixture_deck() {
    let (base, _guard) = spawn_test_server();

    let resp = select_fixture(&base);

    assert_eq!(200, resp.status);
    assert_eq!(
        Some("application/json; charset=utf-8"),
        resp.header("Content-Type")
    );
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("review", body["kind"], "body: {body}");
    assert_eq!("review", body["phase"], "body: {body}");
    assert_eq!("2 + 2", body["card"]["front"], "body: {body}");
    assert_eq!("flip", body["mode"], "body: {body}");
    assert_eq!("recall", body["depth"], "body: {body}");
    assert_eq!(2, body["remaining"], "body: {body}");
    assert_eq!(2, body["initial"], "body: {body}");
}

#[test]
fn get_api_state_reflects_the_active_session_after_select() {
    let (base, _guard) = spawn_test_server();
    select_fixture(&base);

    let resp = http(&base, "GET", "/api/state", &[], &[]);

    assert_eq!(200, resp.status);
    assert_eq!(
        Some("application/json; charset=utf-8"),
        resp.header("Content-Type")
    );
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("review", body["phase"], "body: {body}");
    assert_eq!("2 + 2", body["card"]["front"], "body: {body}");
}

#[test]
fn post_api_grade_passed_returns_the_next_state_dto() {
    let (base, _guard) = spawn_test_server();
    select_fixture(&base);

    let resp = post_gated(&base, "/api/grade", r#"{"grade":"passed"}"#);

    assert_eq!(200, resp.status);
    assert_eq!(
        Some("application/json; charset=utf-8"),
        resp.header("Content-Type")
    );
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    // The fixture's second card, not "done" — the two-card deck exists
    // precisely so a grade advances within the session instead of ending it.
    assert_eq!("review", body["phase"], "body: {body}");
    assert_eq!("3 + 3", body["card"]["front"], "body: {body}");
    assert_eq!(1, body["passed"], "body: {body}");
    assert_eq!(1, body["remaining"], "body: {body}");
}

#[test]
fn every_documented_grade_shape_maps_to_a_review_grade() {
    for (request, passed, failed) in [
        (r#"{"grade":"failed"}"#, 0, 1),
        (r#"{"grade":"partly"}"#, 1, 0),
        (r#"{"grade":"passed"}"#, 1, 0),
        (r#"{"covered":0,"total":2}"#, 0, 1),
        (r#"{"covered":1,"total":2}"#, 1, 0),
        (r#"{"covered":2,"total":2}"#, 1, 0),
    ] {
        let (base, _guard) = spawn_test_server();
        select_fixture(&base);

        let resp = post_gated(&base, "/api/grade", request);

        assert_eq!(200, resp.status, "request: {request}");
        let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(passed, body["passed"], "request: {request}, body: {body}");
        assert_eq!(failed, body["failed"], "request: {request}, body: {body}");
    }
}

#[test]
fn a_grade_is_on_disk_before_its_response_returns() {
    let (base, guard) = spawn_test_server();
    select_fixture(&base);

    let resp = post_gated(&base, "/api/grade", r#"{"grade":"passed"}"#);

    assert_eq!(200, resp.status);
    let document = progress_root(guard.dir.path()).join("deck-sample.json");
    let json = std::fs::read_to_string(&document).unwrap_or_default();
    assert!(
        json.contains("\"card-s1\"") && json.contains("\"history\""),
        "the graded card persists without waiting for a session transition: {json}"
    );
}

#[test]
fn a_concurrent_writer_surfaces_save_error_in_the_review_state() {
    let (base, guard) = spawn_test_server();
    select_fixture(&base);

    let clean = post_gated(&base, "/api/grade", r#"{"grade":"passed"}"#);
    let body: serde_json::Value = serde_json::from_slice(&clean.body).unwrap();
    assert!(body.get("save_error").is_none(), "clean session: {body}");

    let document = progress_root(guard.dir.path()).join("deck-sample.json");
    let mut other = Store::open_deck(&document, "deck-sample", "sample.md").unwrap();
    other.get_or_insert("card-elsewhere");
    other.save().unwrap();

    let conflicted = post_gated(&base, "/api/grade", r#"{"grade":"passed"}"#);
    let body: serde_json::Value = serde_json::from_slice(&conflicted.body).unwrap();
    assert!(
        body["save_error"]
            .as_str()
            .is_some_and(|error| error.contains("stale")),
        "conflicted session: {body}"
    );
}

#[test]
fn get_api_doctor_returns_200_with_doctor_rows() {
    let (base, _guard) = spawn_test_server();

    let resp = http(&base, "GET", "/api/doctor", &[], &[]);

    assert_eq!(200, resp.status);
    assert_eq!(
        Some("application/json; charset=utf-8"),
        resp.header("Content-Type")
    );
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    let rows = body["rows"].as_array().expect("rows is an array");
    assert!(!rows.is_empty(), "body: {body}");
    assert!(rows.iter().any(|r| r["name"] == "config"), "body: {body}");
    assert!(
        rows.iter().any(|r| {
            r["name"] == "log"
                && r["detail"]
                    .as_str()
                    .is_some_and(|detail| detail.contains(".log"))
        }),
        "body: {body}"
    );
}

#[test]
fn api_doctor_reports_a_bad_value_in_either_config_file() {
    for bad_file in ["shared", "profile"] {
        let (base, _guard) = spawn_test_server_impl_with(
            TEST_TOKEN,
            |_dir| {},
            open_instance_store,
            |dir, options| {
                let config_dir = dir.join("config");
                let profiles = config_dir.join("profiles");
                std::fs::create_dir_all(&profiles).unwrap();
                let shared = config_dir.join("config.toml");
                let profile = profiles.join("main.toml");
                let bad = "[log]\nmax_bytes = 0\n";
                std::fs::write(&shared, if bad_file == "shared" { bad } else { "" }).unwrap();
                std::fs::write(
                    &profile,
                    format!(
                        "decks_root = {:?}\n{}",
                        dir,
                        if bad_file == "profile" { bad } else { "" }
                    ),
                )
                .unwrap();
                options.config_files = vec![shared, profile];
            },
        );

        let response = http(&base, "GET", "/api/doctor", &[], &[]);
        assert_eq!(200, response.status, "{bad_file}");
        let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
        let config = body["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == "config")
            .unwrap();
        assert_eq!("fail", config["status"], "{bad_file}: {body}");
        assert!(
            config["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains(if bad_file == "shared" {
                    "config.toml"
                } else {
                    "main.toml"
                })),
            "{bad_file}: {body}"
        );
    }
}

/// The doctor's binary probes spawn subprocesses; a parked probe must not
/// hold the application state hostage. The fake backend signals a marker
/// file, then parks on a FIFO until the test releases it: while parked, an
/// independent `/api/state` request must answer. Condition-gated end to end;
/// the only waits are bounded condition polls and a bounded receive.
#[test]
fn a_parked_doctor_binary_probe_does_not_block_state_requests() {
    let fake_dir = TempDir::new().unwrap();
    let started = fake_dir.path().join("started");
    let fifo = fake_dir.path().join("release.fifo");
    mkfifo_at(&fifo);
    let script = fake_dir.path().join("parked-backend");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\n: > {started}\nread _ < {fifo}\n",
            started = started.display(),
            fifo = fifo.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

    let (base, _guard) = spawn_full_server(Some(&script));

    let doctor_base = base.clone();
    let doctor = thread::spawn(move || http(&doctor_base, "GET", "/api/doctor", &[], &[]));

    let probe_started = Instant::now();
    while !started.exists() {
        assert!(
            probe_started.elapsed() < HANG_BUDGET,
            "the doctor probe never spawned the fake backend"
        );
        thread::sleep(Duration::from_millis(5));
    }

    let (tx, rx) = std::sync::mpsc::channel();
    let state_base = base.clone();
    thread::spawn(move || {
        let _ = tx.send(http(&state_base, "GET", "/api/state", &[], &[]));
    });
    let state = rx.recv_timeout(HANG_BUDGET);
    // Release the parked probe before asserting, so a regression fails this
    // test instead of wedging the suite on a never-finishing doctor.
    release_fifo(&fifo);

    let state = state.expect("/api/state must answer while the doctor probe is parked");
    assert_eq!(200, state.status);
    let doctor = doctor.join().unwrap();
    assert_eq!(200, doctor.status);
}

/// ADR 0027: a dirty store whose flush fails must refuse replacement and
/// keep the session active, so repeating the same request retries the flush
/// once the filesystem is repaired. The store save is broken deterministically
/// by dropping write permission on the state root.
#[test]
fn a_failed_flush_refuses_deselect_until_the_store_saves_again() {
    let (base, guard) = spawn_test_server();
    let resp = select_fixture(&base);
    assert_eq!(200, resp.status);

    let state_dir = private_state_root(guard.dir());
    break_state_dir(&state_dir);

    // The introduce itself replies 200 with `save_error` set (existing
    // contract); the store is now dirty with an unsaved mutation.
    let resp = post_gated(&base, "/api/introduce", "{}");
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert!(
        body["save_error"].as_str().is_some(),
        "the broken state root must surface save_error: {body}"
    );

    // Replacement is refused while the dirty flush cannot land.
    let resp = post_json(&base, "/api/deselect", "{}");
    assert_eq!(500, resp.status);
    let resp = http(&base, "GET", "/api/state", &[], &[]);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("review", body["phase"], "the session must survive: {body}");

    // Repair the filesystem; repeating the request retries the flush.
    repair_state_dir(&state_dir);
    let resp = post_json(&base, "/api/deselect", "{}");
    assert_eq!(200, resp.status);
    let resp = http(&base, "GET", "/api/state", &[], &[]);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("select", body["phase"], "{body}");
}

/// Concurrent same-name imports race place_deck's collision check and its
/// per-name temp file unless one owner serializes destination writes. Each
/// round fires two distinct bodies at one fresh name from two threads:
/// exactly one may land, and the landed file must be exactly the winner's
/// text, never a crossover of the loser's bytes.
#[test]
fn concurrent_same_name_imports_land_exactly_one_intact_deck() {
    let (base, guard) = spawn_test_server();
    for round in 0..25 {
        let name = format!("race-{round}.md");
        let texts = [
            format!("## alpha {round}\nfirst body\n"),
            format!("## beta {round}\nsecond body\n"),
        ];
        let mut handles = Vec::new();
        for text in texts.clone() {
            let base = base.clone();
            let name = name.clone();
            handles.push(thread::spawn(move || {
                let body = serde_json::json!({ "name": name, "text": text });
                let resp = post_json(&base, "/api/import", &body.to_string());
                (resp.status, text)
            }));
        }
        let outcomes: Vec<(u16, String)> = handles.into_iter().map(|h| h.join().unwrap()).collect();

        let winners: Vec<&(u16, String)> = outcomes
            .iter()
            .filter(|(status, _)| *status == 200)
            .collect();
        assert_eq!(
            1,
            winners.len(),
            "round {round}: exactly one import may land: {outcomes:?}"
        );
        // Landing stamps ids into the file, so assert on the body lines: the
        // winner's text is present and no byte of the loser's ever is.
        let landed = std::fs::read_to_string(guard.dir().join(&name)).unwrap();
        let (_, winner_text) = winners[0];
        let loser_text = outcomes
            .iter()
            .find(|(status, _)| *status != 200)
            .map(|(_, text)| text.clone())
            .unwrap();
        let winner_line = winner_text.lines().last().unwrap();
        let loser_line = loser_text.lines().last().unwrap();
        assert!(
            landed.contains(winner_line),
            "round {round}: winner body missing: {landed:?}"
        );
        assert!(
            !landed.contains(loser_line),
            "round {round}: loser bytes crossed over: {landed:?}"
        );
    }
}

#[test]
fn health_answers_app_and_profile_without_the_token_and_no_version() {
    let (base, _guard) = spawn_test_server();

    let resp = http_without_token(&base, "GET", "/health", &[], &[]);

    assert_eq!(200, resp.status, "{}", String::from_utf8_lossy(&resp.body));
    assert_eq!(
        serde_json::json!({"app": "alix", "profile": "test"}),
        serde_json::from_slice::<serde_json::Value>(&resp.body).unwrap()
    );
}

#[test]
fn health_answers_200_to_a_foreign_origin() {
    let (base, _guard) = spawn_test_server();

    let resp = http_without_token(
        &base,
        "GET",
        "/health",
        &[("Origin", "https://example.org")],
        &[],
    );

    assert_eq!(200, resp.status, "{}", String::from_utf8_lossy(&resp.body));
}

#[test]
fn get_api_pair_returns_200_with_the_pairing_url() {
    let (base, _guard) = spawn_test_server();

    let resp = http(&base, "GET", "/api/pair", &[], &[]);

    assert_eq!(200, resp.status);
    assert_eq!(
        Some("application/json; charset=utf-8"),
        resp.header("Content-Type")
    );
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    // `review_options` builds a loopback `PairInfo`: no other device
    // could reach it, so no QR is rendered.
    assert_eq!(pairing_url(&base, TEST_TOKEN), body["url"], "body: {body}");
    assert_eq!(false, body["lan"], "body: {body}");
    assert!(body["svg"].is_null(), "body: {body}");
}

#[test]
fn a_missing_bearer_token_yields_401_with_an_empty_body() {
    let (base, _guard) = spawn_test_server_with("secret");

    let resp = http_without_token(&base, "GET", "/api/state", &[], &[]);

    assert_eq!(401, resp.status);
    assert!(resp.body.is_empty(), "body: {:?}", resp.body);
}

#[test]
fn the_correct_bearer_token_is_accepted() {
    let (base, _guard) = spawn_test_server_with("secret");

    let resp = http(
        &base,
        "GET",
        "/api/state",
        &[("Authorization", "Bearer secret")],
        &[],
    );

    assert_eq!(200, resp.status);
}

#[test]
fn the_launch_link_serves_the_page_and_an_api_request_with_only_a_query_token_is_refused() {
    let (base, _guard) = spawn_test_server();

    let page = http_without_token(&base, "GET", &format!("/?token={TEST_TOKEN}"), &[], &[]);
    let api = http_without_token(
        &base,
        "GET",
        &format!("/api/version?token={TEST_TOKEN}"),
        &[],
        &[],
    );

    assert_eq!(
        (200, Some("text/html; charset=utf-8")),
        (page.status, page.header("Content-Type")),
        "the launch link's page"
    );
    assert_eq!(
        (401, true),
        (api.status, api.body.is_empty()),
        "/api/version with the right token only in its query"
    );
}

#[test]
fn a_wrong_bearer_token_yields_401() {
    let (base, _guard) = spawn_test_server_with("secret");

    let resp = http(
        &base,
        "GET",
        "/api/state",
        &[("Authorization", "Bearer wrong")],
        &[],
    );

    assert_eq!(401, resp.status);
}

#[test]
fn post_api_grade_with_a_malformed_body_yields_400() {
    let (base, _guard) = spawn_test_server();
    select_fixture(&base);

    // Neither the `{grade}` nor the `{covered, total}` shape `/api/grade`
    // documents (`docs/API.md` §5) — valid JSON, but not a body it accepts.
    let resp = post_gated(&base, "/api/grade", r#"{"nonsense":true}"#);

    assert_eq!(400, resp.status);
    assert!(resp.body.is_empty(), "body: {:?}", resp.body);
}

#[test]
fn post_api_grade_with_no_active_session_yields_409() {
    let (base, _guard) = spawn_test_server();

    let resp = post_gated(&base, "/api/grade", r#"{"grade":"passed"}"#);

    assert_eq!(409, resp.status);
    assert!(resp.body.is_empty(), "body: {:?}", resp.body);
}

#[test]
fn get_api_nope_yields_404() {
    let (base, _guard) = spawn_test_server();

    let resp = http(&base, "GET", "/api/nope", &[], &[]);

    assert_eq!(404, resp.status);
    assert!(resp.body.is_empty(), "body: {:?}", resp.body);
}

#[test]
fn get_root_returns_the_html_shell_with_revalidation_metadata() {
    let (base, _guard) = spawn_test_server_with("secret");

    let resp = http_without_token(&base, "GET", "/", &[], &[]);

    assert_eq!(200, resp.status);
    assert_eq!(
        Some("text/html; charset=utf-8"),
        resp.header("Content-Type")
    );
    assert_eq!(Some("no-cache"), resp.header("Cache-Control"));
    assert!(
        String::from_utf8_lossy(&resp.body).contains("<title>alix</title>"),
        "body: {:?}",
        resp.body
    );
}

#[test]
fn adult_and_shared_assets_are_public_no_cache_and_allowlisted() {
    let (base, _guard) = spawn_test_server_with("secret");

    for (path, content_type, marker) in [
        ("/review.css", "text/css; charset=utf-8", ":root"),
        (
            "/review.js",
            "application/javascript; charset=utf-8",
            "boot()",
        ),
    ] {
        let resp = http_without_token(&base, "GET", path, &[], &[]);
        assert_eq!(200, resp.status, "path: {path}");
        assert_eq!(
            Some(content_type),
            resp.header("Content-Type"),
            "path: {path}"
        );
        assert_eq!(
            Some("no-cache"),
            resp.header("Cache-Control"),
            "path: {path}"
        );
        assert!(
            String::from_utf8_lossy(&resp.body).contains(marker),
            "path: {path}"
        );
    }

    for (path, content_type, body) in [
        (
            "/theme.css",
            "text/css; charset=utf-8",
            include_str!("../web/shared/theme.css"),
        ),
        (
            "/theme.js",
            "application/javascript; charset=utf-8",
            include_str!("../web/shared/theme.js"),
        ),
        (
            "/alix-logo.js",
            "application/javascript; charset=utf-8",
            include_str!("../web/shared/alix-logo.js"),
        ),
    ] {
        let resp = http_without_token(&base, "GET", path, &[], &[]);
        assert_eq!(200, resp.status, "path: {path}");
        assert_eq!(
            Some(content_type),
            resp.header("Content-Type"),
            "path: {path}"
        );
        assert_eq!(
            Some("no-cache"),
            resp.header("Cache-Control"),
            "path: {path}"
        );
        assert_eq!(body.as_bytes(), resp.body, "path: {path}");
    }

    let resp = http_without_token(&base, "GET", "/review/nope.js", &[], &[]);
    assert_eq!(404, resp.status);
    assert!(resp.body.is_empty(), "body: {:?}", resp.body);
}

#[test]
fn kids_assets_are_public_no_cache_and_allowlisted() {
    let (base, _guard) = spawn_test_server_with("secret");

    for (path, content_type, marker) in [
        ("/kids.css", "text/css; charset=utf-8", ":root"),
        (
            "/kids.js",
            "application/javascript; charset=utf-8",
            "createKidsPicker",
        ),
    ] {
        let resp = http_without_token(&base, "GET", path, &[], &[]);
        assert_eq!(200, resp.status, "path: {path}");
        assert_eq!(
            Some(content_type),
            resp.header("Content-Type"),
            "path: {path}"
        );
        assert_eq!(
            Some("no-cache"),
            resp.header("Cache-Control"),
            "path: {path}"
        );
        assert!(
            String::from_utf8_lossy(&resp.body).contains(marker),
            "path: {path}"
        );
    }

    let resp = http_without_token(&base, "GET", "/kids/nope.js", &[], &[]);
    assert_eq!(404, resp.status);
    assert!(resp.body.is_empty(), "body: {:?}", resp.body);
}

#[test]
fn font_route_returns_the_vendored_bytes_with_immutable_metadata() {
    let (base, _guard) = spawn_test_server_with("secret");

    let resp = http_without_token(&base, "GET", "/fonts/ibm-plex-sans-400.woff2", &[], &[]);

    assert_eq!(200, resp.status);
    assert_eq!(Some("font/woff2"), resp.header("Content-Type"));
    assert_eq!(
        Some("public, max-age=31536000, immutable"),
        resp.header("Cache-Control")
    );
    assert_eq!(Some(&b"wOF2"[..]), resp.body.get(..4));
}

#[test]
fn get_img_with_an_unknown_key_yields_410() {
    let (base, _guard) = spawn_test_server();

    let resp = http_without_token(&base, "GET", "/img/badkey", &[], &[]);

    assert_eq!(410, resp.status);
    assert!(resp.body.is_empty(), "body: {:?}", resp.body);
}

#[test]
fn a_current_picture_key_whose_file_is_missing_answers_404_and_an_unknown_key_410() {
    const GIF: &[u8] = b"GIF89a\x01\0\x01\0";
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        std::fs::write(dir.join("pixel.gif"), GIF).unwrap();
        std::fs::write(
            dir.join("image.md"),
            "---\nformat-version: 1\nid: \"deck-image\"\n---\n\
             ## Pixel\n![pixel](pixel.gif)\n<!-- id: card-pixel -->\n",
        )
        .unwrap();
    });
    let browse = post_json(&base, "/api/browse", r#"{"deck":"image.md"}"#);
    let body: serde_json::Value = serde_json::from_slice(&browse.body).unwrap();
    let current = body["cards"][0]["images_back"][0]["src"]
        .as_str()
        .unwrap_or_else(|| panic!("the picture has an address: {body}"))
        .to_string();
    assert_eq!(
        200,
        http_without_token(&base, "GET", &current, &[], &[]).status,
        "the current key serves its file"
    );
    std::fs::remove_file(guard.dir().join("pixel.gif")).unwrap();

    let missing = http_without_token(&base, "GET", &current, &[], &[]);
    let unknown = http_without_token(&base, "GET", "/img/0000000000000000", &[], &[]);

    assert_eq!(
        (404, 410),
        (missing.status, unknown.status),
        "(a current key whose file is gone, a key the server never issued)"
    );
    assert!(
        missing.body.is_empty() && unknown.body.is_empty(),
        "both refusals have an empty body: {:?} {:?}",
        missing.body,
        unknown.body
    );
    let names = |resp: &HttpResp| {
        let mut names: Vec<String> = resp
            .headers
            .keys()
            .map(|k| k.to_ascii_lowercase())
            .collect();
        names.sort();
        names
    };
    assert_eq!(
        names(&missing),
        names(&unknown),
        "the two refusals differ in their status only"
    );
}

#[test]
fn image_route_returns_the_registered_file_bytes_and_type() {
    const GIF: &[u8] = b"GIF89a\x01\0\x01\0";
    let (base, _guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        std::fs::write(dir.join("pixel.gif"), GIF).unwrap();
        std::fs::write(
            dir.join("image.md"),
            "---\nformat-version: 1\nid: \"deck-image\"\n---\n\
             ## Pixel\n![pixel](pixel.gif)\n<!-- id: card-pixel -->\n",
        )
        .unwrap();
    });

    let browse = post_json(&base, "/api/browse", r#"{"deck":"image.md"}"#);
    assert_eq!(200, browse.status);
    let body: serde_json::Value = serde_json::from_slice(&browse.body).unwrap();
    let src = body["cards"][0]["images_back"][0]["src"]
        .as_str()
        .expect("the image has a registered URL");

    let image = http_without_token(&base, "GET", src, &[], &[]);
    assert_eq!(200, image.status);
    assert_eq!(Some("image/gif"), image.header("Content-Type"));
    assert_eq!(GIF, image.body);
}

// macOS file systems refuse a name that is not UTF-8.
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn a_picture_under_a_folder_whose_name_is_not_utf8_serves_its_file() {
    use std::os::unix::ffi::OsStrExt;
    const GIF: &[u8] = b"GIF89a\x01\0\x01\0";
    let dir = tempfile::Builder::new()
        .prefix(std::ffi::OsStr::from_bytes(b"alix-\xe9t\xe9-"))
        .tempdir()
        .unwrap();
    std::fs::write(dir.path().join("sample.md"), FIXTURE_DECK).unwrap();
    std::fs::write(dir.path().join("pixel.gif"), GIF).unwrap();
    std::fs::write(
        dir.path().join("image.md"),
        "---\nformat-version: 1\nid: \"deck-image\"\n---\n\
         ## Pixel\n![pixel](pixel.gif)\n<!-- id: card-pixel -->\n",
    )
    .unwrap();
    let (base, server, handle) =
        launch_over(dir.path(), TEST_TOKEN, open_instance_store, |_, _| {});
    let _guard = Guard {
        server,
        handle: Some(handle),
        dir,
    };
    let browse = post_json(&base, "/api/browse", r#"{"deck":"image.md"}"#);
    let body: serde_json::Value = serde_json::from_slice(&browse.body).unwrap();
    let address = body["cards"][0]["images_back"][0]["src"]
        .as_str()
        .unwrap_or_else(|| panic!("the picture has an address: {body}"))
        .to_string();
    assert_eq!(
        200,
        http_without_token(&base, "GET", &address, &[], &[]).status,
        "the address the browse handed out for its own picture ({address})"
    );
}

#[test]
fn an_icon_listed_while_a_review_is_open_serves_its_file() {
    const GIF: &[u8] = b"GIF89a\x01\0\x01\0";
    let (base, _guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        let workspace = dir.join("gallery");
        std::fs::create_dir_all(workspace.join("decks")).unwrap();
        std::fs::create_dir_all(workspace.join("assets")).unwrap();
        std::fs::write(workspace.join("alix.toml"), "title = \"Gallery\"\n").unwrap();
        std::fs::write(workspace.join("assets/icon.png"), GIF).unwrap();
        std::fs::write(
            workspace.join("decks/one.md"),
            "---\nformat-version: 1\nid: \"deck-gallery\"\n---\n## q\na\n<!-- id: card-g1 -->\n",
        )
        .unwrap();
    });
    let selected = post_json(&base, "/api/select", r#"{"deck":"gallery/one.md"}"#);
    assert_eq!(
        200, selected.status,
        "precondition: a review session is open"
    );
    let list = get_json(&base, "/api/decks");
    let icon = list["workspaces"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["name"] == "gallery"))
        .and_then(|row| row["icon"].as_str())
        .unwrap_or_else(|| panic!("the workspace row has an icon: {list}"))
        .to_string();
    assert_eq!(
        200,
        http_without_token(&base, "GET", &icon, &[], &[]).status,
        "the icon address the listing just handed out, while a review is open"
    );
}

#[test]
fn an_icon_gone_from_the_last_listing_answers_410() {
    const GIF: &[u8] = b"GIF89a\x01\0\x01\0";
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        let workspace = dir.join("gallery");
        std::fs::create_dir_all(workspace.join("decks")).unwrap();
        std::fs::create_dir_all(workspace.join("assets")).unwrap();
        std::fs::write(workspace.join("alix.toml"), "title = \"Gallery\"\n").unwrap();
        std::fs::write(workspace.join("assets/icon.png"), GIF).unwrap();
        std::fs::write(
            workspace.join("decks/one.md"),
            "---\nformat-version: 1\nid: \"deck-gallery\"\n---\n## q\na\n<!-- id: card-g1 -->\n",
        )
        .unwrap();
    });
    let list = get_json(&base, "/api/decks");
    let icon = list["workspaces"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["name"] == "gallery"))
        .and_then(|row| row["icon"].as_str())
        .unwrap_or_else(|| panic!("the workspace row has an icon: {list}"))
        .to_string();
    std::fs::remove_dir_all(guard.dir().join("gallery")).unwrap();
    let relisted = get_json(&base, "/api/decks");
    assert!(
        !relisted.to_string().contains(&icon),
        "precondition: the last listing no longer carries {icon}: {relisted}"
    );
    assert_eq!(
        410,
        http_without_token(&base, "GET", &icon, &[], &[]).status,
        "an icon key absent from the last deck listing, with no session"
    );
}

#[test]
fn two_launches_give_one_picture_two_keys_and_a_path_hash_answers_410() {
    const GIF: &[u8] = b"GIF89a\x01\0\x01\0";
    let (first, guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        std::fs::write(dir.join("pixel.gif"), GIF).unwrap();
        std::fs::write(
            dir.join("image.md"),
            "---\nformat-version: 1\nid: \"deck-image\"\n---\n\
             ## Pixel\n![pixel](pixel.gif)\n<!-- id: card-pixel -->\n",
        )
        .unwrap();
        let workspace = dir.join("gallery");
        std::fs::create_dir_all(workspace.join("decks")).unwrap();
        std::fs::create_dir_all(workspace.join("assets")).unwrap();
        std::fs::write(workspace.join("alix.toml"), "title = \"Gallery\"\n").unwrap();
        std::fs::write(workspace.join("assets/icon.png"), GIF).unwrap();
        std::fs::write(
            workspace.join("decks/one.md"),
            "---\nformat-version: 1\nid: \"deck-gallery\"\n---\n## q\na\n<!-- id: card-g1 -->\n",
        )
        .unwrap();
    });
    let picture = |base: &str| -> String {
        let browse = post_json(base, "/api/browse", r#"{"deck":"image.md"}"#);
        assert_eq!(200, browse.status, "browse answers");
        let body: serde_json::Value = serde_json::from_slice(&browse.body).unwrap();
        body["cards"][0]["images_back"][0]["src"]
            .as_str()
            .unwrap_or_else(|| panic!("the picture has an address: {body}"))
            .to_string()
    };
    let icon = |base: &str| -> String {
        let list = get_json(base, "/api/decks");
        list["workspaces"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["name"] == "gallery"))
            .and_then(|row| row["icon"].as_str())
            .unwrap_or_else(|| panic!("the workspace row has an icon: {list}"))
            .to_string()
    };
    let path_hash = |path: &Path| -> String {
        let mut hasher = twox_hash::XxHash64::default();
        std::hash::Hasher::write(&mut hasher, path.to_string_lossy().as_bytes());
        format!("/img/{:016x}", std::hash::Hasher::finish(&hasher))
    };
    let status = |base: &str, path: &str| http_without_token(base, "GET", path, &[], &[]).status;

    let first_icon = icon(&first);
    assert_eq!(200, status(&first, &first_icon), "launch 1 serves its icon");
    let first_picture = picture(&first);
    assert_eq!(
        200,
        status(&first, &first_picture),
        "launch 1 serves its picture"
    );

    let (second, guard) = restart_test_server(guard);
    let dir = guard.dir();

    let second_icon = icon(&second);
    assert_ne!(
        first_icon, second_icon,
        "one icon, two launches, two addresses"
    );
    assert_eq!(
        200,
        status(&second, &second_icon),
        "launch 2 serves its own icon address"
    );
    assert_eq!(
        410,
        status(&second, &first_icon),
        "launch 2 refuses launch 1's icon address"
    );
    assert_eq!(
        410,
        status(&second, &path_hash(&dir.join("gallery/assets/icon.png"))),
        "an icon address computed from the path alone"
    );

    let second_picture = picture(&second);
    assert_ne!(
        first_picture, second_picture,
        "one picture, two launches, two addresses"
    );
    assert_eq!(
        200,
        status(&second, &second_picture),
        "launch 2 serves its own address"
    );
    assert_eq!(
        410,
        status(&second, &first_picture),
        "launch 2 refuses launch 1's address"
    );
    assert_eq!(
        410,
        status(&second, &path_hash(&dir.join("pixel.gif"))),
        "an address computed from the path alone"
    );
}

// ── Browse ──────────────────────────────────────────────────────────────

#[test]
fn post_api_browse_returns_a_browse_dto_with_the_fixture_cards() {
    let (base, _guard) = spawn_test_server();

    let resp = post_json(&base, "/api/browse", r#"{"deck":"sample.md"}"#);

    assert_eq!(200, resp.status);
    assert_eq!(
        Some("application/json; charset=utf-8"),
        resp.header("Content-Type")
    );
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("browse", body["phase"], "body: {body}");
    let cards = body["cards"].as_array().expect("cards is an array");
    assert_eq!(2, cards.len(), "body: {body}");
    assert_eq!("2 + 2", cards[0]["front"], "body: {body}");
}

#[test]
fn post_api_browse_with_an_unknown_deck_yields_400() {
    let (base, _guard) = spawn_test_server();

    let resp = post_json(&base, "/api/browse", r#"{"deck":"nope.md"}"#);

    assert_eq!(400, resp.status);
    assert!(resp.body.is_empty(), "body: {:?}", resp.body);
}

#[test]
fn post_api_browse_serializes_card_images_as_lists_with_alt() {
    // A back card carries two image embeds (the second without an alt); a
    // divided front card carries one. Both sides serialize as ordered
    // `{ src, alt }` lists, with no scalar `img`/`img_back` keys.
    const IMG_DECK: &str = "---\nformat-version: 1\nid: \"deck-images\"\n---\n## Back images\nWaxing\n\
                            ![a moon](moon.png)\n![](crescent.png)\n<!-- id: card-bi1 -->\n\n\
                            ## Front image\n![the sun](sun.png)\n\n\
                            ---\nThe sun\n<!-- id: card-fi1 -->\n";
    let (base, _guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        std::fs::write(dir.join("images.md"), IMG_DECK).unwrap();
    });

    let resp = post_json(&base, "/api/browse", r#"{"deck":"images.md"}"#);
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    let cards = body["cards"].as_array().expect("cards is an array");
    assert_eq!(2, cards.len(), "body: {body}");

    // Card 0: two back images, no front image; each is a `{ src, alt }` object,
    // the src a `/img/<key>` URL as before.
    let back = cards[0]["images_back"]
        .as_array()
        .expect("images_back is a list");
    assert_eq!(2, back.len(), "two back images: {body}");
    assert!(
        back[0]["src"].as_str().unwrap().starts_with("/img/"),
        "src is an /img/ url: {body}"
    );
    assert_eq!("a moon", back[0]["alt"], "first image's alt: {body}");
    assert!(back[1]["alt"].is_null(), "second image has no alt: {body}");
    assert!(
        cards[0]["images"].as_array().unwrap().is_empty(),
        "back card has no front image: {body}"
    );

    // Card 1: one front image, no back image.
    let front = cards[1]["images"].as_array().expect("images is a list");
    assert_eq!(1, front.len(), "one front image: {body}");
    assert_eq!("the sun", front[0]["alt"], "front image alt: {body}");
    assert!(
        cards[1]["images_back"].as_array().unwrap().is_empty(),
        "front card has no back image: {body}"
    );

    assert!(cards[0].get("img").is_none(), "no scalar img key: {body}");
    assert!(
        cards[0].get("img_back").is_none(),
        "no scalar img_back key: {body}"
    );
}

// ── Deck drawer ─────────────────────────────────────────────────────────

#[test]
fn post_api_deck_drawer_returns_a_flat_heatmap_for_the_fixture_deck() {
    let (base, _guard) = spawn_test_server();

    let resp = post_json(&base, "/api/deck-drawer", r#"{"deck":"sample.md"}"#);

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert!(
        body["topologies"].as_array().unwrap().is_empty(),
        "no augmentation was ever generated: body: {body}"
    );
    // Both fixture cards are stamped but never shown (a fresh store), so each
    // reads as the unseen tier: one heatmap cell per card.
    assert_eq!(
        serde_json::json!([{"tier": "unseen", "locked": false}, {"tier": "unseen", "locked": false}]),
        body["heatmap"],
        "body: {body}"
    );
    assert!(
        body.get("deck_due").is_none(),
        "the drawer carries no deck_due: {body}"
    );
    assert!(
        body["description"].is_null(),
        "no description in the fixture: {body}"
    );
}

#[test]
fn post_api_deck_drawer_reads_acknowledged_and_shown_cards_both_as_seen() {
    // Under ADR 0035 the tier reads what the learner DID, so an acknowledged
    // card is not `learning` ("correct at least once") without any answer:
    // with no pass anywhere both cards sit at `seen`.
    let (base, _guard) = spawn_test_server();
    select_fixture(&base);
    post_gated(&base, "/api/introduce", "{}");

    let resp = post_json(&base, "/api/deck-drawer", r#"{"deck":"sample.md"}"#);

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    let cells = body["heatmap"].as_array().unwrap();
    assert_eq!(2, cells.len(), "one cell per card: {body}");
    assert_eq!(
        serde_json::json!([{"tier": "seen", "locked": false}, {"tier": "unseen", "locked": false}]),
        body["heatmap"],
        "the acknowledged card is seen; the merely displayed one is nothing: {body}"
    );
    assert_eq!(2, body["total"], "body: {body}");
    assert_eq!(1, body["seen"], "only the acknowledgment recorded: {body}");
    assert_eq!(0, body["graduated"], "nothing graduated yet: {body}");
    assert_eq!(0, body["retired"], "nothing retired yet: {body}");
}

#[test]
fn post_api_deck_drawer_counts_nothing_after_a_bare_select() {
    // Presentation writes nothing (ADR 0035): merely being displayed leaves
    // no trace, so a bare select changes no tier and no funnel count.
    let (base, _guard) = spawn_test_server();
    select_fixture(&base);

    let resp = post_json(&base, "/api/deck-drawer", r#"{"deck":"sample.md"}"#);

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(
        serde_json::json!([{"tier": "unseen", "locked": false}, {"tier": "unseen", "locked": false}]),
        body["heatmap"],
        "being shown a card records nothing: {body}"
    );
    assert_eq!(0, body["seen"], "body: {body}");
    let seen = body["seen"].as_u64().unwrap();
    let graduated = body["graduated"].as_u64().unwrap();
    let retired = body["retired"].as_u64().unwrap();
    let total = body["total"].as_u64().unwrap();
    assert!(
        retired <= graduated && graduated <= seen && seen <= total,
        "the funnel still nests under the presented predicate: {body}"
    );
}

#[test]
fn post_api_deck_drawer_with_an_unknown_deck_still_returns_the_empty_default_dto() {
    // `/api/deck-drawer` never errors (docs/API.md): an unresolvable name still
    // gets 200 with the empty default, not a 400.
    let (base, _guard) = spawn_test_server();

    let resp = post_json(&base, "/api/deck-drawer", r#"{"deck":"nope.md"}"#);

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert!(
        body["topologies"].as_array().unwrap().is_empty(),
        "body: {body}"
    );
    assert!(
        body["heatmap"].as_array().unwrap().is_empty(),
        "body: {body}"
    );
    assert!(body["description"].is_null(), "body: {body}");
}

/// The drawer loads the member deck itself, so a workspace manifest's
/// `[defaults]` must reach that load: without them the deck carries half the
/// cards a session drills, and every funnel count and heatmap cell describes a
/// deck the learner never sees.
#[test]
fn post_api_deck_drawer_applies_a_workspace_manifests_defaults() {
    let (base, _guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        let members = dir.join("reversible").join("decks");
        std::fs::create_dir_all(&members).unwrap();
        std::fs::write(
            dir.join("reversible").join("alix.toml"),
            "title = \"Reversible\"\n\n[defaults]\ndirection = \"both\"\n",
        )
        .unwrap();
        std::fs::write(
            members.join("vocab.md"),
            "---\nformat-version: 1\nid: \"deck-reversible\"\n---\n## hund\ndog\n<!-- id: card-rvhund -->\n",
        )
        .unwrap();
    });

    let resp = post_json(
        &base,
        "/api/deck-drawer",
        r#"{"deck":"reversible/vocab.md"}"#,
    );

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(
        2, body["total"],
        "one authored card under `direction = both` is two cards: {body}"
    );
    assert_eq!(
        2,
        body["heatmap"].as_array().unwrap().len(),
        "one heatmap cell per direction: {body}"
    );
}

#[test]
fn a_picker_row_applies_its_workspace_manifests_defaults() {
    let (base, _guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        let members = dir.join("reversible").join("decks");
        std::fs::create_dir_all(&members).unwrap();
        std::fs::write(
            dir.join("reversible").join("alix.toml"),
            "title = \"Reversible\"\n\n[defaults]\ndirection = \"both\"\n",
        )
        .unwrap();
        std::fs::write(
            members.join("vocab.md"),
            "---\nformat-version: 1\nid: \"deck-reversible\"\n---\n## hund\ndog\n<!-- id: card-rvhund -->\n",
        )
        .unwrap();
    });

    let selected = post_json(&base, "/api/select", r#"{"deck":"reversible/vocab.md"}"#);
    assert_eq!(200, selected.status);
    let session: serde_json::Value = serde_json::from_slice(&selected.body).unwrap();
    assert_eq!(
        2, session["initial"],
        "one authored card under `direction = both` is a two-card sitting: {session}"
    );
    assert_eq!(
        200,
        post_gated(&base, "/api/grade", r#"{"grade":"passed"}"#).status
    );

    let decks: serde_json::Value =
        serde_json::from_slice(&http(&base, "GET", "/api/decks", &[], &[]).body).unwrap();
    let row = decks["workspaces"]
        .as_array()
        .expect("workspaces is an array")
        .iter()
        .find(|w| w["name"] == "reversible")
        .unwrap_or_else(|| panic!("no `reversible` workspace row: {decks}"))["members"][0]
        .clone();
    assert_eq!(
        true, row["reviewable_recall"],
        "the untouched half of the pair is due at Recall: {row}"
    );
    assert_eq!(
        true, row["new_cards"],
        "the untouched half of the pair has no progress: {row}"
    );
}

// ── Reset ───────────────────────────────────────────────────────────────

#[test]
fn post_api_reset_clears_the_fixture_decks_progress() {
    let (base, _guard) = spawn_test_server();
    select_fixture(&base);
    // Grade the first card so it has stored progress to clear.
    post_gated(&base, "/api/grade", r#"{"grade":"passed"}"#);

    let resp = post_json(&base, "/api/reset", r#"{"deck":"sample.md"}"#);

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("sample.md", body["deck"], "body: {body}");
    assert_eq!(
        1, body["cards_cleared"],
        "only the graded card has an entry; presentation writes nothing: {body}"
    );
}

#[test]
fn post_api_reset_with_an_unknown_deck_yields_400() {
    let (base, _guard) = spawn_test_server();

    let resp = post_json(&base, "/api/reset", r#"{"deck":"nope.md"}"#);

    assert_eq!(400, resp.status);
    assert!(resp.body.is_empty(), "body: {:?}", resp.body);
}

// ── Library removal ─────────────────────────────────────────────────────

#[test]
fn removal_preview_names_workspace_stakes_without_exposing_host_paths() {
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, write_animals_workspace);
    assert_eq!(
        200,
        post_json(&base, "/api/select", r#"{"deck":"animals/one.md"}"#).status
    );
    assert_eq!(200, post_gated(&base, "/api/introduce", "{}").status);
    assert_eq!(200, post_json(&base, "/api/deselect", "{}").status);

    let resp = post_json(
        &base,
        "/api/library/remove/preview",
        r#"{"name":"animals"}"#,
    );

    assert_eq!(
        200,
        resp.status,
        "body: {}",
        String::from_utf8_lossy(&resp.body)
    );
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("animals", body["target"]);
    assert_eq!("workspace", body["kind"]);
    assert_eq!(2, body["decks"]);
    assert_eq!(1, body["cards_with_progress"]);
    assert!(body["earliest_review_ms"].is_number(), "body: {body}");
    assert!(
        body["files"]
            .as_array()
            .is_some_and(|files| !files.is_empty()),
        "body: {body}"
    );
    assert!(
        !String::from_utf8_lossy(&resp.body).contains(&guard.dir().display().to_string()),
        "the response must never expose absolute host paths: {body}"
    );
}

#[test]
fn removal_is_rejected_while_a_study_session_is_active() {
    let (base, guard) = spawn_test_server();
    assert_eq!(200, select_fixture(&base).status);
    let preview = post_json(
        &base,
        "/api/library/remove/preview",
        r#"{"name":"sample.md"}"#,
    );
    assert_eq!(200, preview.status);

    let resp = post_json(&base, "/api/library/remove", r#"{"name":"sample.md"}"#);

    assert_eq!(409, resp.status);
    assert!(guard.dir().join("sample.md").is_file());
}

#[test]
fn removing_a_workspace_preserves_unowned_source_files_and_refreshes_the_catalog() {
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        write_animals_workspace(dir);
        std::fs::write(dir.join("animals/source.txt"), "keep\n").unwrap();
        std::fs::write(dir.join("animals/decks/notes.md"), "keep\n").unwrap();
    });

    let resp = post_json(&base, "/api/library/remove", r#"{"name":"animals"}"#);

    assert_eq!(
        200,
        resp.status,
        "body: {}",
        String::from_utf8_lossy(&resp.body)
    );
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("workspace", body["kind"]);
    assert_eq!(2, body["decks_removed"]);
    assert_eq!(false, body["directory_removed"]);
    assert!(!guard.dir().join("animals/alix.toml").exists());
    assert!(!guard.dir().join("animals/decks/one.md").exists());
    assert!(!guard.dir().join("animals/decks/two.md").exists());
    assert_eq!(
        "keep\n",
        std::fs::read_to_string(guard.dir().join("animals/source.txt")).unwrap()
    );
    assert_eq!(
        "keep\n",
        std::fs::read_to_string(guard.dir().join("animals/decks/notes.md")).unwrap()
    );

    let decks = http(&base, "GET", "/api/decks", &[], &[]);
    let body: serde_json::Value = serde_json::from_slice(&decks.body).unwrap();
    assert!(
        body["workspaces"]
            .as_array()
            .unwrap()
            .iter()
            .all(|workspace| workspace["name"] != "animals"),
        "the removed workspace must leave the catalog: {body}"
    );
}

#[test]
fn removing_a_workspace_member_drops_the_retained_progress_snapshot() {
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, write_animals_workspace);
    let member = guard.dir().join("animals/decks/one.md");
    let original = std::fs::read(&member).unwrap();
    assert_eq!(
        200,
        post_json(&base, "/api/select", r#"{"deck":"animals/one.md"}"#).status
    );
    assert_eq!(200, post_gated(&base, "/api/introduce", "{}").status);
    assert_eq!(200, post_json(&base, "/api/deselect", "{}").status);

    let removed = post_json(&base, "/api/library/remove", r#"{"name":"animals/one.md"}"#);
    assert_eq!(
        200,
        removed.status,
        "body: {}",
        String::from_utf8_lossy(&removed.body)
    );
    std::fs::write(&member, original).unwrap();

    let decks = http(&base, "GET", "/api/decks", &[], &[]);
    let body: serde_json::Value = serde_json::from_slice(&decks.body).unwrap();
    let row = body["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|workspace| workspace["name"] == "animals")
        .unwrap()["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|member| member["name"] == "animals/one.md")
        .unwrap();
    assert_eq!("new", row["state"], "row: {row}");
    assert_eq!(true, row["reviewable_recall"], "row: {row}");
}

#[test]
fn removing_a_loose_deck_drops_its_recent_entry() {
    let (base, guard) = spawn_test_server();
    assert_eq!(200, select_fixture(&base).status);
    assert_eq!(200, post_json(&base, "/api/deselect", "{}").status);

    let resp = post_json(&base, "/api/library/remove", r#"{"name":"sample.md"}"#);

    assert_eq!(200, resp.status);
    let recent: serde_json::Value =
        serde_json::from_slice(&std::fs::read(recent_path(guard.dir())).unwrap()).unwrap();
    assert!(recent.as_array().unwrap().is_empty(), "recent: {recent}");
}

#[test]
fn a_partial_removal_returns_safe_completed_and_failed_artifacts() {
    let (base, guard) = spawn_test_server();
    let progress = progress_root(guard.dir()).join("deck-sample.json");
    std::fs::create_dir_all(progress.join("entry")).unwrap();

    let resp = post_json(&base, "/api/library/remove", r#"{"name":"sample.md"}"#);

    assert_eq!(
        500,
        resp.status,
        "body: {}",
        String::from_utf8_lossy(&resp.body)
    );
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("removal incomplete", body["error"]);
    assert_eq!(".alix/progress/deck-sample.json", body["failed"]);
    assert!(
        body["completed"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item == "sample.md"),
        "body: {body}"
    );
    assert!(body["recovery"].as_str().unwrap().contains("alix doctor"));
    assert!(
        !String::from_utf8_lossy(&resp.body).contains(&guard.dir().display().to_string()),
        "the response must never expose absolute host paths: {body}"
    );
}

#[test]
fn removal_rejects_unknown_and_plain_folder_targets() {
    let (base, _guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        let folder = dir.join("plain");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("deck.md"), FIXTURE_DECK).unwrap();
    });

    for name in ["missing", "plain"] {
        let body = serde_json::json!({ "name": name }).to_string();
        assert_eq!(
            400,
            post_json(&base, "/api/library/remove/preview", &body).status,
            "preview accepted {name}"
        );
        assert_eq!(
            400,
            post_json(&base, "/api/library/remove", &body).status,
            "removal accepted {name}"
        );
    }
}

// ── Import ──────────────────────────────────────────────────────────────

#[test]
fn post_api_import_lands_an_md_deck_and_reports_its_card_count() {
    let (base, _guard) = spawn_test_server();

    let resp = post_json(
        &base,
        "/api/import",
        r###"{"name":"extra.md","text":"## f\nb\n"}"###,
    );

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("extra.md", body["deck"], "body: {body}");
    assert_eq!(1, body["cards"], "body: {body}");
}

#[test]
fn post_api_import_converts_a_tsv_upload_to_a_deck() {
    let (base, _guard) = spawn_test_server();

    let resp = post_json(
        &base,
        "/api/import",
        r#"{"name":"cards.tsv","text":"Front1\tBack1\nFront2\tBack2\n"}"#,
    );

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(2, body["cards"], "body: {body}");
    assert!(
        body["deck"].as_str().unwrap().ends_with(".md"),
        "body: {body}"
    );
}

#[test]
fn post_api_import_with_an_unrecognized_extension_yields_400() {
    let (base, _guard) = spawn_test_server();

    let resp = post_json(
        &base,
        "/api/import",
        r#"{"name":"cards.csv","text":"whatever"}"#,
    );

    assert_eq!(400, resp.status);
}

#[test]
fn post_api_import_with_unparseable_tsv_yields_400() {
    let (base, _guard) = spawn_test_server();

    let resp = post_json(
        &base,
        "/api/import",
        r#"{"name":"bad.tsv","text":"no tabs at all here\n"}"#,
    );

    assert_eq!(400, resp.status);
}

#[test]
fn post_api_import_with_a_malformed_body_yields_400() {
    let (base, _guard) = spawn_test_server();

    let resp = post_json(&base, "/api/import", r#"{"oops":true}"#);

    assert_eq!(400, resp.status);
}

// ── Check (typed evidence, no grade recorded) ────────────────────────────

#[test]
fn post_api_check_reports_a_correct_typed_answer_without_recording_a_grade() {
    let (base, _guard) = spawn_test_server();
    select_fixture(&base);

    let resp = post_gated(&base, "/api/check", r#"{"lines":["4"]}"#);

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(true, body["passed"], "body: {body}");
    let results = body["results"].as_array().unwrap();
    assert_eq!(1, results.len(), "body: {body}");
    assert_eq!("4", results[0]["input"], "body: {body}");
    assert_eq!("4", results[0]["expected"], "body: {body}");
    assert_eq!(true, results[0]["passed"], "body: {body}");

    // Evidence only: the session is still on the same card, ungraded.
    let state = http(&base, "GET", "/api/state", &[], &[]);
    let state_body: serde_json::Value = serde_json::from_slice(&state.body).unwrap();
    assert_eq!("2 + 2", state_body["card"]["front"], "body: {state_body}");
    assert_eq!(0, state_body["passed"], "body: {state_body}");
}

#[test]
fn post_api_check_with_a_wrong_answer_reports_failure() {
    let (base, _guard) = spawn_test_server();
    select_fixture(&base);

    let resp = post_gated(&base, "/api/check", r#"{"lines":["5"]}"#);

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(false, body["passed"], "body: {body}");
    assert_eq!(false, body["results"][0]["passed"], "body: {body}");
}

#[test]
fn post_api_check_derives_orderedness_from_the_mode_not_the_client() {
    // A `reveal: line` deck at Reconstruct renders TypeLine: the check is
    // position-sensitive by the server's own derivation alone; the request
    // carries no ordering flag.
    let (base, _guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        std::fs::write(
            dir.join("steps.md"),
            "---\nformat-version: 1\nid: \"deck-steps\"\n---\n## steps\none\ntwo\n<!-- reveal: line -->\n<!-- id: card-st1 -->\n",
        )
        .unwrap();
    });
    let resp = post_json(
        &base,
        "/api/select",
        r#"{"deck":"steps.md","depth":"reconstruct"}"#,
    );
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("typeline", body["mode"], "body: {body}");

    // The right lines in the wrong order must fail a TypeLine check.
    let resp = post_gated(&base, "/api/check", r#"{"lines":["two","one"]}"#);

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(false, body["passed"], "body: {body}");

    // The client submits one field at a time and reads the result count to
    // decide whether another field is owed. A first line must come back as
    // progress, never as a finished card with the rest marked wrong.
    let resp = post_gated(&base, "/api/check", r#"{"lines":["one"]}"#);
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(
        1,
        body["results"].as_array().expect("results").len(),
        "one submitted line owes one result: {body}"
    );
    assert_eq!(
        false, body["passed"],
        "one line cannot finish a two-line answer: {body}"
    );

    let resp = post_gated(&base, "/api/check", r#"{"lines":["one","two"]}"#);
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(
        2,
        body["results"].as_array().expect("results").len(),
        "the closing submission covers every line: {body}"
    );
    assert_eq!(true, body["passed"], "both lines in order pass: {body}");

    // One result per line SENT, surplus included: a client one field out of
    // step must see the mismatch rather than a clean pass over a truncated
    // request.
    let resp = post_gated(&base, "/api/check", r#"{"lines":["one","two","surplus"]}"#);
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    let results = body["results"].as_array().expect("results");
    assert_eq!(
        3,
        results.len(),
        "the surplus line owes a result too: {body}"
    );
    assert_eq!("", results[2]["expected"], "it matches nothing: {body}");
    assert_eq!(false, results[2]["passed"], "and it fails: {body}");
    assert_eq!(
        false, body["passed"],
        "a surplus line is not a complete answer: {body}"
    );
}

#[test]
fn post_api_check_with_a_malformed_body_yields_400() {
    let (base, _guard) = spawn_test_server();
    select_fixture(&base);

    let resp = post_gated(&base, "/api/check", r#"{"nonsense":true}"#);

    assert_eq!(400, resp.status);
}

#[test]
fn post_api_check_with_no_active_session_yields_409() {
    let (base, _guard) = spawn_test_server();

    let resp = post_gated(&base, "/api/check", r#"{"lines":["4"]}"#);

    assert_eq!(409, resp.status);
}

// ── Choose (multiple choice, Recognize depth) ────────────────────────────

#[test]
fn post_api_choose_reports_the_correct_index_for_a_recognize_session() {
    let (base, _guard) = spawn_full_server(None);

    let resp = post_json(
        &base,
        "/api/select",
        r#"{"deck":"choice-armed.md","depth":"recognize"}"#,
    );
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("recognize", body["depth"], "body: {body}");
    assert_eq!("choice", body["mode"], "body: {body}");
    let choices = body["choices"]
        .as_array()
        .expect("a recognize session offers choices");
    assert_eq!(4, choices.len(), "body: {body}");
    let front = body["card"]["front"].as_str().unwrap();
    let expected = choice_answer(front);
    let correct_index = choices
        .iter()
        .position(|c| c.as_str() == Some(expected))
        .unwrap_or_else(|| panic!("the correct answer {expected:?} is among {choices:?}"));

    let resp = post_choice(&base, correct_index);

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(correct_index, body["chosen"], "body: {body}");
    assert_eq!(correct_index, body["correct"], "body: {body}");
    assert_eq!(true, body["passed"], "body: {body}");
}

const MULTI_CHOICE_DECK: &str = "---\nchoices: multiple\nid: \"deck-multichoice\"\n---\n\
## Which of these are even?\n- [x] 2\n- [x] 4\n- [ ] 3\n- [ ] 5\n<!-- id: card-m1 -->\n";

fn post_choice_multi(base: &str, indices: &[usize]) -> HttpResp {
    let state = http(base, "GET", "/api/state", &[], &[]);
    let body: serde_json::Value = serde_json::from_slice(&state.body).unwrap_or_default();
    let revision = body["study_revision"].as_u64().unwrap_or(0).to_string();
    let card = body["card"]["id"].as_str().unwrap_or_default();
    let list = serde_json::to_string(indices).unwrap();
    http(
        base,
        "POST",
        "/api/choose",
        &[
            ("Content-Type", "application/json"),
            ("X-Alix-Study-Revision", &revision),
        ],
        format!(r#"{{"indices":{list},"card":"{card}"}}"#).as_bytes(),
    )
}

#[test]
fn a_choices_multiple_deck_serves_the_flag_and_grades_the_exact_set() {
    let (base, _guard) = spawn_full_server_fixture(
        None,
        |dir| std::fs::write(dir.join("multi.md"), MULTI_CHOICE_DECK).unwrap(),
        |_opts| {},
    );
    let resp = post_json(
        &base,
        "/api/select",
        r#"{"deck":"multi.md","depth":"recognize"}"#,
    );
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(true, body["choices_multiple"], "body: {body}");
    let choices = body["choices"]
        .as_array()
        .expect("a select-all pick is served");
    assert_eq!(4, choices.len(), "body: {body}");
    let correct: Vec<usize> = choices
        .iter()
        .enumerate()
        .filter(|(_, c)| matches!(c.as_str(), Some("2" | "4")))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(
        2,
        correct.len(),
        "both correct options are among the pick: {body}"
    );

    let resp = post_choice_multi(&base, &[correct[1], correct[0], correct[0]]);
    assert_eq!(200, resp.status);
    let graded: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(
        true, graded["passed"],
        "an unordered, duplicated exact set passes: {graded}"
    );
    assert_eq!(
        serde_json::json!(correct),
        graded["chosen"],
        "the echo is normalized: {graded}"
    );
    assert_eq!(serde_json::json!(correct), graded["correct"], "{graded}");

    let resp = post_choice_multi(&base, &correct[..1]);
    assert_eq!(200, resp.status);
    let graded: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(false, graded["passed"], "a subset fails: {graded}");
}

#[test]
fn a_pick_shape_that_mismatches_its_question_yields_400() {
    let (base, _guard) = spawn_full_server_fixture(
        None,
        |dir| std::fs::write(dir.join("multi.md"), MULTI_CHOICE_DECK).unwrap(),
        |_opts| {},
    );
    let resp = post_json(
        &base,
        "/api/select",
        r#"{"deck":"multi.md","depth":"recognize"}"#,
    );
    assert_eq!(200, resp.status);
    let resp = post_choice(&base, 0);
    assert_eq!(
        400, resp.status,
        "a single index against a select-all question"
    );

    let resp = post_json(
        &base,
        "/api/select",
        r#"{"deck":"choice-armed.md","depth":"recognize"}"#,
    );
    assert_eq!(200, resp.status);
    let resp = post_choice_multi(&base, &[0]);
    assert_eq!(
        400, resp.status,
        "an index set against a single-answer question"
    );
}

#[test]
fn a_table_deck_serves_sampled_choices_and_asks_its_title_at_recognize() {
    let (base, _guard) = spawn_full_server(None);

    let resp = post_json(
        &base,
        "/api/select",
        r#"{"deck":"vocab-table.md","depth":"recognize"}"#,
    );
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("recognize", body["depth"], "body: {body}");
    assert_eq!("choice", body["mode"], "body: {body}");

    assert!(
        body["card"].get("context").is_none() && body["card"].get("context_runs").is_none(),
        "the title travels in the front, not beside it: {body}"
    );
    let front = body["card"]["front"].as_str().unwrap();
    let cell = front
        .strip_prefix("German numbers\n• ")
        .unwrap_or_else(|| panic!("the title asks and the cell follows as a bullet: {front:?}"));
    let expected = table_answer(cell);
    let choices = body["choices"]
        .as_array()
        .expect("column sampling arms the pick with no augment cache");
    assert_eq!(4, choices.len(), "body: {body}");
    let column = ["one", "two", "three", "four", "five"];
    assert!(
        choices
            .iter()
            .all(|c| column.contains(&c.as_str().unwrap_or_default())),
        "every option comes from the meaning column: {body}"
    );
    let correct_index = choices
        .iter()
        .position(|c| c.as_str() == Some(expected))
        .unwrap_or_else(|| panic!("the correct answer {expected:?} is among {choices:?}"));

    let resp = post_choice(&base, correct_index);
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(true, body["passed"], "body: {body}");
}

#[test]
fn choices_keep_their_order_across_state_pulls_while_the_card_is_on_screen() {
    // Returning from the tutor re-pulls /api/state while the client keeps its
    // answered feedback as INDICES (chosen/correct). If the served option
    // order shifts between the answer and that re-pull, the indices decorate
    // the wrong options and a wrong pick renders as "correct".
    let (base, _guard) = spawn_full_server(None);
    let resp = post_json(
        &base,
        "/api/select",
        r#"{"deck":"choice-armed.md","depth":"recognize"}"#,
    );
    let first: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    let before = first["choices"].clone();

    post_choice(&base, 0);
    let resp = http(&base, "GET", "/api/state", &[], &[]);
    let after: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();

    assert_eq!(
        first["card"]["front"], after["card"]["front"],
        "the session stays on the answered card while its feedback shows"
    );
    assert_eq!(
        before, after["choices"],
        "the option order must not shift while the card is on screen"
    );
}

#[test]
fn choices_keep_their_order_across_a_full_tutor_round_trip() {
    // The reported flow: answer a choice card, open
    // the tutor, ask a question, save the conversation as a note (which
    // rewrites the deck file and mutates the in-memory card), close the tutor
    // (the client re-pulls /api/state) — the option order must survive it all.
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let fake = fake_reply(scripts.path(), "a condensed tutor note");
    let (base, _guard) = spawn_full_server(Some(&fake));
    let resp = post_json(
        &base,
        "/api/select",
        r#"{"deck":"choice-armed.md","depth":"recognize"}"#,
    );
    let first: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    let before = first["choices"].clone();
    assert!(before.is_array(), "body: {first}");

    post_choice(&base, 0);
    post_gated(
        &base,
        "/api/ask",
        r#"{"question":"why is that the answer?"}"#,
    );
    poll_until(&base, "/api/ask", |b| b["thinking"] == false);
    post_gated(&base, "/api/ask/note", "{}");
    poll_until(&base, "/api/ask", |b| b["thinking"] == false);

    let resp = http(&base, "GET", "/api/state", &[], &[]);
    let after: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(
        first["card"]["front"], after["card"]["front"],
        "the session stays on the answered card through the tutor round trip"
    );
    assert_eq!(
        before, after["choices"],
        "the option order must not shift across the tutor round trip"
    );
}

#[test]
fn recognize_is_unavailable_and_empty_on_an_unaugmented_deck() {
    // Recognize is pick-only: an un-augmented deck can build no pick, so the
    // listing greys it out (`can_recognize` false) and a Recognize session over
    // it schedules nothing at all — no plain-flip fallback.
    let (base, _guard) = spawn_full_server(None);

    let resp = http(&base, "GET", "/api/decks", &[], &[]);
    let decks: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    let recent = decks["recent"].as_array().expect("recent decks");
    let find = |name: &str| {
        recent
            .iter()
            .find(|d| d["name"] == name)
            .unwrap_or_else(|| panic!("deck {name} not listed: {decks}"))
    };
    assert_eq!(
        false,
        find("choice.md")["can_recognize"],
        "un-augmented deck can't recognize"
    );
    assert_eq!(
        true,
        find("choice-armed.md")["can_recognize"],
        "the armed deck can recognize"
    );

    // Selecting Recognize on the un-augmented deck schedules nothing.
    let resp = post_json(
        &base,
        "/api/select",
        r#"{"deck":"choice.md","depth":"recognize"}"#,
    );
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert!(body["card"].is_null(), "no card scheduled: {body}");
    assert_eq!("done", body["phase"], "empty recognize session: {body}");
    assert_eq!(0, body["initial"], "nothing entered the roster: {body}");
    assert!(
        body["next_due_ms"].is_null(),
        "nothing is scheduled, so the done payload carries no next-due instant: {body}"
    );
}

#[test]
fn choice_options_with_ai_distractors_keep_their_order_across_pulls() {
    // The reported shape at full fidelity: a card with AI distractors
    // cached, served as a choice, answered, then the state re-pulled (the
    // tutor-close pull). The order must hold on both the Recognize path
    // (seen card) and the introduction path (unseen card).
    const CLOZE_DECK: &str = "---\nformat-version: 1\nid: \"deck-frb\"\n---\n## What is frb, in one sentence?\n\
        A code-generation tool generating the FFI glue on both sides.\n<!-- id: card-frb1 -->\n";
    for seed_store in [true, false] {
        let (base, _guard) = spawn_full_server_fixture(
            None,
            |dir| {
                std::fs::write(dir.join("frb.md"), CLOZE_DECK).unwrap();
                let cards = parser::parse_str("frb.md", CLOZE_DECK).unwrap();
                let deck_path = dir.join("frb.md");
                let fixture_state = state_root(dir);
                let deck = alix::deck::Deck::load(&deck_path).unwrap();
                let mut cache = alix::augment::AugmentCache::open_for_deck(&deck).unwrap();
                for c in &cards {
                    cache.set_distractors(
                        &c.id().unwrap(),
                        vec!["IPC".into(), "RPC".into(), "a REST API".into()],
                        c.content_fingerprint,
                    );
                }
                cache.save().unwrap();
                if seed_store {
                    let mut store = alix::state::open_store(&deck_path, &fixture_state).unwrap();
                    for c in &cards {
                        store.get_or_insert(&c.id().unwrap());
                    }
                    store.save().unwrap();
                }
            },
            |_opts| {},
        );
        let resp = post_json(
            &base,
            "/api/select",
            r#"{"deck":"frb.md","depth":"recognize"}"#,
        );
        let first: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
        let before = first["choices"].clone();
        assert!(
            before.is_array(),
            "expected a choice question (seed_store={seed_store}): {first}"
        );

        post_choice(&base, 0);
        let resp = http(&base, "GET", "/api/state", &[], &[]);
        let after: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(
            first["card"]["front"], after["card"]["front"],
            "same card (seed_store={seed_store})"
        );
        assert_eq!(
            before, after["choices"],
            "option order shifted (seed_store={seed_store})"
        );
    }
}

/// A deck whose Recognize pool is exhausted (every pick-capable card already
/// recognized) must not answer a bare select with an empty done and nothing
/// else: the DTO carries the gap — how many cards wait at Recall, and how
/// many no pick can be built for — so the summary can point at the two real
/// exits (continue at Recall, or augment choices) instead of "come back
/// later".
#[test]
fn an_exhausted_recognize_deck_reports_the_gap_not_a_bare_empty_done() {
    const MIXED: &str = "---\nformat-version: 1\nid: \"deck-choicemixed\"\nchoices: single\n---\n\
        ## pick 1\n- [x] right\n- [ ] wrong-a\n- [ ] wrong-b\n<!-- id: card-cm1 -->\n\n\
        ## pick 2\n- [x] yes\n- [ ] no-a\n- [ ] no-b\n<!-- id: card-cm2 -->\n\n\
        ## plain 1\nback 3\n<!-- id: card-cm3 -->\n\n\
        ## plain 2\nback 4\n<!-- id: card-cm4 -->\n\n\
        ## plain 3\nback 5\n<!-- id: card-cm5 -->\n";
    let (base, _guard) = spawn_full_server_fixture(
        None,
        |dir| {
            std::fs::write(dir.join("choice-mixed.md"), MIXED).unwrap();
            let cards = parser::parse_str("choice-mixed.md", MIXED).unwrap();
            let deck_path = dir.join("choice-mixed.md");
            let fixture_state = state_root(dir);
            let mut store = alix::state::open_store(&deck_path, &fixture_state).unwrap();
            for c in cards.iter().filter(|c| !c.authored_distractors.is_empty()) {
                let s = store.get_or_insert(&c.id().unwrap());
                s.introduced_ms = Some(1_000);
                s.recognize = Some(alix::store::FsrsState {
                    stability: 30.0,
                    state: 2,
                    due_ms: 2_000_000_000_000,
                    ..Default::default()
                });
            }
            store.save().unwrap();
        },
        |_opts| {},
    );

    let resp = post_json(&base, "/api/select", r#"{"deck":"choice-mixed.md"}"#);
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("review", body["phase"], "mixed-deck default body: {body}");
    assert_eq!("recall", body["depth"], "mixed-deck default body: {body}");
    assert!(
        body["recognize_gap"].is_null(),
        "mixed-deck Recall default has no Recognize gap: {body}"
    );
    assert_eq!(200, post_json(&base, "/api/deselect", "{}").status);

    let resp = post_json(
        &base,
        "/api/select",
        r#"{"deck":"choice-mixed.md","depth":"recognize"}"#,
    );
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("done", body["phase"], "body: {body}");
    assert_eq!("recognize", body["depth"], "body: {body}");
    let gap = &body["recognize_gap"];
    assert!(
        gap.is_object(),
        "an exhausted Recognize done must carry recognize_gap: {body}"
    );
    assert!(
        gap["recall"].as_u64().unwrap_or(0) >= 3,
        "the three never-seen plain cards wait at Recall: {body}"
    );
    assert_eq!(
        3, gap["unaugmented"],
        "the three plain cards can build no pick: {body}"
    );

    // The gap never leaks onto other depths or unfinished sessions: a Recall
    // select over the same deck serves cards, and its state carries no gap.
    let resp = post_json(
        &base,
        "/api/select",
        r#"{"deck":"choice-mixed.md","depth":"recall"}"#,
    );
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("review", body["phase"], "body: {body}");
    assert!(
        body["recognize_gap"].is_null(),
        "no gap outside an exhausted Recognize done: {body}"
    );
}

#[test]
fn selecting_with_skip_introduction_serves_a_fresh_card_for_grading() {
    let (base, _guard) = spawn_test_server();
    let resp = post_json(
        &base,
        "/api/select",
        r#"{"deck":"sample.md","skip_introduction":true}"#,
    );
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(
        false, body["introducing"],
        "a fresh card is served for a grade, not an introduction: {body}"
    );
    assert!(
        body["choices"].is_null(),
        "no introduction question either: {body}"
    );

    let resp = post_gated(&base, "/api/grade", r#"{"grade":"passed"}"#);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(
        1, body["passed"],
        "the first sight counts as a review: {body}"
    );
    assert_eq!(0, body["introduced"], "and introduces nothing: {body}");
}

/// Seeing an answer and leaving persists nothing, so the card is met as new
/// next sitting, and no reveal endpoint exists.
#[test]
fn abandoning_a_card_reintroduces_it_as_new_and_reveal_is_not_an_endpoint() {
    let (base, _guard) = spawn_test_server();
    let resp = select_fixture(&base);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(true, body["introducing"], "a fresh card starts new: {body}");
    let front = body["card"]["front"].as_str().unwrap().to_string();

    let resp = post_gated(&base, "/api/reveal", "{}");
    assert_eq!(404, resp.status, "`/api/reveal` is not an endpoint");

    post_json(&base, "/api/deselect", "{}");
    let resp = select_fixture(&base);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(
        true, body["introducing"],
        "nothing persisted: the card re-introduces as new: {body}"
    );
    assert_eq!(
        front,
        body["card"]["front"].as_str().unwrap_or_default(),
        "same card, met again from scratch: {body}"
    );
}

/// Introducing every fresh pick of a Recognize sitting parks them behind the
/// introduction floor: the done summary then shows "N still due" beside a disabled
/// Continue: a contradiction unless the state says when one opens.
/// `next_due_ms` must carry the floor-open instant even
/// at Recognize, where the schedule-wide next-due is undefined.
#[test]
fn a_recognize_done_with_floored_cards_says_when_one_opens() {
    const MIXED: &str = "---\nformat-version: 1\nid: \"deck-choicecool\"\nchoices: single\n---\n\
        ## cool 1\n- [x] right\n- [ ] wrong-a\n- [ ] wrong-b\n<!-- id: card-cc1 -->\n\n\
        ## cool 2\n- [x] yes\n- [ ] no-a\n- [ ] no-b\n<!-- id: card-cc2 -->\n\n\
        ## cool plain\nback\n<!-- id: card-cc3 -->\n";
    let (base, _guard) = spawn_full_server_fixture(
        None,
        |dir| std::fs::write(dir.join("choice-cool.md"), MIXED).unwrap(),
        |_opts| {},
    );

    let resp = post_json(
        &base,
        "/api/select",
        r#"{"deck":"choice-cool.md","depth":"recognize"}"#,
    );
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("review", body["phase"], "two fresh picks serve: {body}");

    post_gated(&base, "/api/introduce", "{}");
    let resp = post_gated(&base, "/api/introduce", "{}");
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();

    assert_eq!(
        "done", body["phase"],
        "both picks introduced and floored ends the sitting: {body}"
    );
    assert_eq!(
        0, body["due_left"],
        "introduced picks cool behind the introduction cooldown like any depth, \
         so nothing is due yet: {body}"
    );
    assert_eq!(
        false, body["can_restart"],
        "nothing is servable while cooling: {body}"
    );
    assert!(
        body["next_due_ms"].as_u64().is_some(),
        "the summary must say when a floored card opens: {body}"
    );
}

/// The other half of the rule: leaving BEFORE the reveal keeps the card new.
#[test]
fn an_unrevealed_new_card_stays_new_after_abandoning() {
    const ONE: &str = "---\nformat-version: 1\nid: \"deck-unrevealed\"\n---\n\
        ## the only card\nits answer\n<!-- id: card-ur1 -->\n";
    let (base, _guard) = spawn_full_server_fixture(
        None,
        |dir| std::fs::write(dir.join("unrevealed.md"), ONE).unwrap(),
        |_opts| {},
    );

    post_json(&base, "/api/select", r#"{"deck":"unrevealed.md"}"#);
    post_json(&base, "/api/deselect", "{}");
    let resp = post_json(&base, "/api/select", r#"{"deck":"unrevealed.md"}"#);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();

    assert_eq!("review", body["phase"], "body: {body}");
    assert_eq!(
        true, body["introducing"],
        "merely being shown is not an encounter; the card stays new: {body}"
    );
}

#[test]
fn post_api_choose_with_a_malformed_body_yields_400() {
    let (base, _guard) = spawn_test_server();
    select_fixture(&base);

    let resp = post_gated(&base, "/api/choose", r#"{"nonsense":true}"#);

    assert_eq!(400, resp.status);
}

#[test]
fn post_api_choose_with_no_active_session_yields_409() {
    let (base, _guard) = spawn_test_server();

    let resp = post_gated(&base, "/api/choose", r#"{"index":0,"card":"whatever"}"#);

    assert_eq!(409, resp.status);
}

#[test]
fn post_api_choose_without_a_card_id_yields_400() {
    let (base, _guard) = spawn_full_server(None);
    post_json(
        &base,
        "/api/select",
        r#"{"deck":"choice-armed.md","depth":"recognize"}"#,
    );

    let resp = post_gated(&base, "/api/choose", r#"{"index":0}"#);

    assert_eq!(400, resp.status);
}

/// The revision proves the client saw *a* transition, not that it is looking
/// at the card it is answering: a transition that forgot to bump the revision
/// would let a pick be graded against whatever card the server moved on to.
/// Naming the card closes that
/// by construction, so no future transition can reopen it.
#[test]
fn post_api_choose_naming_another_card_yields_409() {
    let (base, _guard) = spawn_full_server(None);
    post_json(
        &base,
        "/api/select",
        r#"{"deck":"choice-armed.md","depth":"recognize"}"#,
    );
    let state = http(&base, "GET", "/api/state", &[], &[]);
    let body: serde_json::Value = serde_json::from_slice(&state.body).unwrap();
    let revision = body["study_revision"]
        .as_u64()
        .expect("revision on state")
        .to_string();
    let current = body["card"]["id"]
        .as_str()
        .expect("the served card carries its id");

    let resp = http(
        &base,
        "POST",
        "/api/choose",
        &[
            ("Content-Type", "application/json"),
            ("X-Alix-Study-Revision", &revision),
        ],
        br#"{"index":0,"card":"0000000000000000000000000"}"#,
    );

    assert_eq!(
        409, resp.status,
        "a pick naming a card other than {current} must be refused"
    );
}

// ── Skip / introduce / restart / deselect ──────────────────────────────────

#[test]
fn post_api_skip_defers_the_current_card_without_grading_it() {
    let (base, _guard) = spawn_test_server();
    select_fixture(&base);

    let resp = post_gated(&base, "/api/skip", "{}");

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("3 + 3", body["card"]["front"], "body: {body}");
    assert_eq!(0, body["passed"], "body: {body}");
    assert_eq!(0, body["failed"], "body: {body}");
    assert_eq!(2, body["remaining"], "body: {body}");
}

#[test]
fn post_api_skip_with_no_active_session_yields_409() {
    let (base, _guard) = spawn_test_server();

    let resp = post_gated(&base, "/api/skip", "{}");

    assert_eq!(409, resp.status);
}

#[test]
fn post_api_introduce_acknowledges_a_never_seen_card_without_grading_it() {
    let (base, _guard) = spawn_test_server();
    let select_resp = select_fixture(&base);
    let select_body: serde_json::Value = serde_json::from_slice(&select_resp.body).unwrap();
    assert_eq!(
        true, select_body["introducing"],
        "a brand-new store has never seen this card: {select_body}"
    );

    let resp = post_gated(&base, "/api/introduce", "{}");

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("review", body["phase"], "body: {body}");
    // Introducing records it (cooling ~1 min, floored out of `remaining`) and
    // moves to the other card, rather than grading it.
    assert_eq!("3 + 3", body["card"]["front"], "body: {body}");
    assert_eq!(0, body["passed"], "body: {body}");
    assert_eq!(0, body["failed"], "body: {body}");
    assert_eq!(
        1, body["introduced"],
        "the introduced card is counted: {body}"
    );
    assert_eq!(1, body["remaining"], "body: {body}");
}

#[test]
fn introducing_every_card_leaves_a_done_session_reporting_the_next_due_instant() {
    let (base, _guard) = spawn_test_server();
    select_fixture(&base);
    // Introduce both fixture cards: each records into an introduction cooldown, so the
    // sitting finishes with nothing due now but a future next-due instant.
    post_gated(&base, "/api/introduce", "{}");
    let resp = post_gated(&base, "/api/introduce", "{}");

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(
        "done", body["phase"],
        "both cards introduced, none due now: {body}"
    );
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let next_due = body["next_due_ms"]
        .as_u64()
        .unwrap_or_else(|| panic!("the done payload must carry next_due_ms: {body}"));
    assert!(
        next_due > now,
        "next due is a future instant (both cards still cooling): {body}"
    );
}

#[test]
fn post_api_introduce_with_no_active_session_yields_409() {
    let (base, _guard) = spawn_test_server();

    let resp = post_gated(&base, "/api/introduce", "{}");

    assert_eq!(409, resp.status);
}

#[test]
fn post_api_restart_rebuilds_the_queue_and_resets_session_stats() {
    let (base, _guard) = spawn_test_server();
    // `cram` makes `restart`'s queue rebuild deterministic regardless of the
    // FSRS interval a "passed" grade schedules — cram serves every non-retired
    // card, due or not (`session::build_queue`).
    post_json(&base, "/api/select", r#"{"deck":"sample.md","cram":true}"#);
    let grade_resp = post_gated(&base, "/api/grade", r#"{"grade":"passed"}"#);
    let grade_body: serde_json::Value = serde_json::from_slice(&grade_resp.body).unwrap();
    assert_eq!(1, grade_body["passed"], "body: {grade_body}");
    assert_eq!("3 + 3", grade_body["card"]["front"], "body: {grade_body}");

    let resp = post_gated(&base, "/api/restart", "{}");

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    // The just-passed "2 + 2" is still cooling behind its floor (floors survive
    // restart), so the rebuilt sitting drops it and serves the untouched card;
    // the stats reset all the same.
    assert_eq!(1, body["remaining"], "body: {body}");
    assert_eq!(0, body["passed"], "body: {body}");
    assert_eq!("3 + 3", body["card"]["front"], "body: {body}");
}

#[test]
fn post_api_restart_with_no_active_session_yields_409() {
    let (base, _guard) = spawn_test_server();

    let resp = post_gated(&base, "/api/restart", "{}");

    assert_eq!(409, resp.status);
}

#[test]
fn post_api_deselect_returns_to_the_picker_state_dto() {
    let (base, _guard) = spawn_test_server();
    select_fixture(&base);

    let resp = post_json(&base, "/api/deselect", "{}");

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("review", body["kind"], "body: {body}");
    assert_eq!("select", body["phase"], "body: {body}");
    assert!(body["card"].is_null(), "body: {body}");
}

// ── Store flush ─────────────────────────────────────────────────────────

#[test]
fn a_grade_persists_immediately_and_survives_deselect() {
    let (base, guard) = spawn_test_server();
    select_fixture(&base);

    let resp = post_gated(&base, "/api/grade", r#"{"grade":"passed"}"#);
    assert_eq!(200, resp.status);

    let on_disk = open_deck_store(guard.dir(), "sample.md");
    assert!(
        on_disk.last_review_ms().is_some(),
        "the grade reaches disk on the grade itself, not at a later transition"
    );

    let resp = post_json(&base, "/api/deselect", "{}");
    assert_eq!(200, resp.status);
    let on_disk = open_deck_store(guard.dir(), "sample.md");
    assert!(
        on_disk.last_review_ms().is_some(),
        "deselect leaves the flushed card in place"
    );
}

#[test]
fn ending_a_session_flushes_every_session_mutation_kind() {
    let (base, guard) = spawn_test_server();
    select_fixture(&base);
    let resp = post_gated(&base, "/api/grade", r#"{"grade":"passed"}"#);
    assert_eq!(200, resp.status);
    let resp = post_gated(&base, "/api/introduce", "{}");
    assert_eq!(200, resp.status);

    let resp = post_json(&base, "/api/deselect", "{}");
    assert_eq!(200, resp.status);

    let on_disk = open_deck_store(guard.dir(), "sample.md");
    assert_eq!(
        2,
        on_disk.len(),
        "both the graded and the introduced card must land on disk"
    );
    assert!(
        on_disk.last_review_ms().is_some(),
        "the graded card's review history must land on disk"
    );
}

#[test]
fn selecting_the_next_deck_flushes_the_previous_session() {
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        std::fs::write(
            dir.join("other.md"),
            "---\nformat-version: 1\nid: \"deck-other\"\n---\n## 7 + 7\n14\n<!-- id: card-o1 -->\n",
        )
        .unwrap();
    });
    select_fixture(&base);
    let resp = post_gated(&base, "/api/grade", r#"{"grade":"passed"}"#);
    assert_eq!(200, resp.status);

    let resp = post_json(&base, "/api/select", r#"{"deck":"other.md"}"#);
    assert_eq!(200, resp.status);

    let on_disk = open_deck_store(guard.dir(), "sample.md");
    assert!(
        on_disk.last_review_ms().is_some(),
        "switching decks without deselecting must flush the previous session's grade"
    );
}

#[test]
fn an_administrative_mutation_still_writes_immediately() {
    let (base, guard) = spawn_test_server();
    select_fixture(&base);
    post_gated(&base, "/api/grade", r#"{"grade":"passed"}"#);
    post_json(&base, "/api/deselect", "{}");

    let resp = post_json(&base, "/api/reset", r#"{"deck":"sample.md"}"#);

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(
        1, body["cards_cleared"],
        "only the graded card has an entry; presentation writes nothing: {body}"
    );
    let on_disk = open_deck_store(guard.dir(), "sample.md");
    assert_eq!(
        None,
        on_disk.last_review_ms(),
        "reset must reach disk right after its response, without a session boundary"
    );
}

#[test]
fn resetting_mid_session_does_not_resurrect_the_cleared_grade() {
    let (base, guard) = spawn_test_server();
    select_fixture(&base);
    let resp = post_gated(&base, "/api/grade", r#"{"grade":"passed"}"#);
    assert_eq!(200, resp.status);

    let resp = post_json(&base, "/api/reset", r#"{"deck":"sample.md"}"#);
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(
        1, body["cards_cleared"],
        "reset must see the in-flight grade; presentation stamps nothing: {body}"
    );

    let resp = post_json(&base, "/api/deselect", "{}");
    assert_eq!(200, resp.status);

    let on_disk = open_deck_store(guard.dir(), "sample.md");
    assert_eq!(
        None,
        on_disk.last_review_ms(),
        "ending the session must not write the cleared grade back to disk"
    );
}

// ── Augment (open / remove / close — no AI on this path) ─────────────────

#[test]
fn post_api_augment_open_reports_coverage_for_the_fixture_deck() {
    let (base, _guard) = spawn_test_server();

    let resp = post_json(&base, "/api/augment/open", r#"{"deck":"sample.md"}"#);

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("sample.md", body["deck"], "body: {body}");
    assert_eq!(2, body["cards"], "body: {body}");
    assert!(body["busy"].is_null(), "body: {body}");
    let rows = body["rows"].as_array().unwrap();
    let choices = rows
        .iter()
        .find(|r| r["kind"] == "choices")
        .expect("a choices row");
    assert_eq!(0, choices["covered"], "body: {body}");
    assert_eq!(2, choices["eligible"], "body: {body}");
}

#[test]
fn post_api_augment_open_with_an_unknown_deck_yields_400() {
    let (base, _guard) = spawn_test_server();

    let resp = post_json(&base, "/api/augment/open", r#"{"deck":"nope.md"}"#);

    assert_eq!(400, resp.status);
}

#[test]
fn a_rejected_augment_open_keeps_the_active_progress_store() {
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        let workspace = dir.join("dupes");
        let decks = workspace.join("decks");
        std::fs::create_dir_all(&decks).unwrap();
        std::fs::write(workspace.join("alix.toml"), "title = \"Duplicates\"\n").unwrap();
        std::fs::write(
            decks.join("one.md"),
            "---\nformat-version: 1\nid: \"deck-one\"\n---\n## first\na\n<!-- id: card-shared -->\n",
        )
        .unwrap();
        std::fs::write(
            decks.join("two.md"),
            "---\nformat-version: 1\nid: \"deck-two\"\n---\n## second\nb\n<!-- id: card-shared -->\n",
        )
        .unwrap();
    });
    assert_eq!(200, select_fixture(&base).status);

    let progress = progress_root(guard.dir()).join("deck-sample.json");
    let before: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&progress).unwrap()).unwrap();

    let rejected = post_json(&base, "/api/augment/open", r#"{"deck":"dupes"}"#);
    assert_eq!(409, rejected.status);

    let introduced = post_gated(&base, "/api/introduce", "{}");
    assert_eq!(200, introduced.status);

    let after: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&progress).unwrap()).unwrap();
    assert!(
        after["revision"].as_u64().unwrap() > before["revision"].as_u64().unwrap(),
        "the accepted mutation must save through the still-active store: before={before}, after={after}"
    );
}

#[test]
fn post_api_augment_remove_on_an_empty_cache_still_succeeds_as_a_noop() {
    let (base, _guard) = spawn_test_server();
    post_json(&base, "/api/augment/open", r#"{"deck":"sample.md"}"#);

    let resp = post_json(&base, "/api/augment/remove", r#"{"target":"choices"}"#);

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    let choices = body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["kind"] == "choices")
        .unwrap();
    assert_eq!(0, choices["covered"], "body: {body}");
}

#[test]
fn post_api_augment_close_returns_the_picker_state_dto() {
    let (base, _guard) = spawn_test_server();
    post_json(&base, "/api/augment/open", r#"{"deck":"sample.md"}"#);

    let resp = post_json(&base, "/api/augment/close", "{}");

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("review", body["kind"], "body: {body}");
    assert_eq!("select", body["phase"], "body: {body}");
}

#[test]
fn get_api_augment_with_no_open_screen_yields_409() {
    let (base, _guard) = spawn_test_server();

    let resp = http(&base, "GET", "/api/augment", &[], &[]);

    assert_eq!(409, resp.status);
}

#[test]
fn post_api_augment_generate_with_a_targets_list_runs_every_target_even_after_one_fails() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    // Notes parses `{"index": "text"}`; choices parses `{"index": ["a", ...]}`.
    // The same fixed reply is a valid note but the wrong shape for choices, so
    // one fake-CLI reply splits the batch into a genuine success and a
    // genuine failure without needing two scripted replies.
    let fake = fake_reply(scripts.path(), r#"{"0": "a note"}"#);
    let (base, _guard) = spawn_full_server(Some(&fake));
    post_json(&base, "/api/augment/open", r#"{"deck":"choice.md"}"#);

    let resp = post_json(
        &base,
        "/api/augment/generate",
        r#"{"targets":[{"target":"notes"},{"target":"choices"}]}"#,
    );
    assert_eq!(200, resp.status);

    let body = poll_until(&base, "/api/augment", |b| {
        b["busy"].is_null() && b["queued"].as_array().is_some_and(|q| q.is_empty())
    });

    let done = body["done"].as_array().unwrap();
    assert!(
        done.iter().any(|t| t == "notes"),
        "notes should have succeeded: body: {body}"
    );
    let failed = body["failed"].as_array().unwrap();
    let choices_failure = failed
        .iter()
        .find(|f| f["target"] == "choices")
        .unwrap_or_else(|| panic!("choices should have been attempted and failed: body: {body}"));
    assert!(
        !choices_failure["error"].as_str().unwrap().is_empty(),
        "body: {body}"
    );
}

#[test]
fn each_batch_target_carries_its_own_guidance() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    // A capturing fake CLI: append each prompt (stdin) to a log before
    // replying, so the test can see exactly what steer each spawned target
    // received. The batch runs targets one at a time in request order, so the
    // log holds the notes prompt first, then the questions prompt.
    let log = scripts.path().join("prompts.log");
    let reply = scripts.path().join("reply.json");
    std::fs::write(&reply, r#"{"0": "a note"}"#).unwrap();
    let fake = scripts.path().join("fake-claude");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\ncat >> {log}\necho '===EOM===' >> {log}\ncat {reply}\n",
            log = log.display(),
            reply = reply.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (base, _guard) = spawn_full_server(Some(&fake));
    post_json(&base, "/api/augment/open", r#"{"deck":"choice.md"}"#);

    let resp = post_json(
        &base,
        "/api/augment/generate",
        r#"{"targets":[{"target":"notes","with":"mnemonic style"},
                       {"target":"questions","with":"vary the angle"}]}"#,
    );
    assert_eq!(200, resp.status);
    poll_until(&base, "/api/augment", |b| {
        b["busy"].is_null() && b["queued"].as_array().is_some_and(|q| q.is_empty())
    });

    let captured = std::fs::read_to_string(&log).unwrap();
    let prompts: Vec<&str> = captured.split("===EOM===").collect();
    assert!(prompts.len() >= 2, "expected two prompts, got: {captured}");
    let (notes, questions) = (prompts[0], prompts[1]);
    assert!(
        notes.contains("mnemonic style") && !notes.contains("vary the angle"),
        "the notes prompt must carry only its own steer: {notes}"
    );
    assert!(
        questions.contains("vary the angle") && !questions.contains("mnemonic style"),
        "the questions prompt must carry only its own steer: {questions}"
    );
}

/// A capturing fake CLI for batch-conversation tests: appends each call's argv
/// to `args.log` and its prompt to `prompt-<n>.log`, then replies with the
/// canned `replies[n]`. A `fail-<n>` marker file makes call n exit 1 instead.
fn fake_conversation_cli(scripts: &TempDir, replies: &[&str]) -> PathBuf {
    for (i, reply) in replies.iter().enumerate() {
        std::fs::write(scripts.path().join(format!("reply-{i}")), reply).unwrap();
    }
    let d = scripts.path().display();
    let fake = scripts.path().join("fake-claude");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\n\
             N=$(cat {d}/n 2>/dev/null || echo 0)\n\
             echo \"$@\" >> {d}/args.log\n\
             cat >> {d}/prompt-$N.log\n\
             echo $((N+1)) > {d}/n\n\
             if [ -f {d}/fail-$N ]; then exit 1; fi\n\
             cat {d}/reply-$N\n"
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    fake
}

/// The uuid following `flag` in a logged argv line.
fn session_id_after(line: &str, flag: &str) -> String {
    line.split_whitespace()
        .skip_while(|w| *w != flag)
        .nth(1)
        .unwrap_or_else(|| panic!("no {flag} id in: {line}"))
        .to_string()
}

#[test]
fn a_batch_reuses_one_claude_session_across_targets() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let reply = r#"{"0": ["w1","w2","w3"]}"#;
    let fake = fake_conversation_cli(&scripts, &[reply, reply]);
    let (base, _guard) = spawn_full_server(Some(&fake));
    post_json(&base, "/api/augment/open", r#"{"deck":"choice.md"}"#);

    let resp = post_json(
        &base,
        "/api/augment/generate",
        r#"{"targets":[{"target":"choices"},{"target":"questions"}]}"#,
    );
    assert_eq!(200, resp.status);
    poll_until(&base, "/api/augment", |b| {
        b["busy"].is_null() && b["queued"].as_array().is_some_and(|q| q.is_empty())
    });

    let args = std::fs::read_to_string(scripts.path().join("args.log")).unwrap();
    let calls: Vec<&str> = args.lines().collect();
    assert_eq!(2, calls.len(), "{args}");
    assert!(calls[0].contains("--session-id"), "{args}");
    assert!(calls[1].contains("--resume"), "{args}");
    let id = session_id_after(calls[0], "--session-id");
    assert!(
        calls[1].contains(&id),
        "one conversation across the batch: {args}"
    );

    let primer = std::fs::read_to_string(scripts.path().join("prompt-0.log")).unwrap();
    let follow_up = std::fs::read_to_string(scripts.path().join("prompt-1.log")).unwrap();
    assert!(
        primer.contains("3 + 3"),
        "the first call lists the cards: {primer}"
    );
    assert!(
        follow_up.contains("already provided in this conversation"),
        "{follow_up}"
    );
    assert!(
        !follow_up.contains("3 + 3"),
        "a follow-up must not re-list the cards: {follow_up}"
    );
}

#[test]
fn a_failed_target_starts_a_fresh_session_for_the_rest_of_the_batch() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let reply = r#"{"0": ["w1","w2","w3"]}"#;
    let fake = fake_conversation_cli(&scripts, &[reply, reply, reply]);
    // The second call (the questions target) dies; the batch must carry on
    // with a FRESH session for keypoints rather than resuming a dead one.
    std::fs::write(scripts.path().join("fail-1"), "").unwrap();
    let (base, _guard) = spawn_full_server(Some(&fake));
    post_json(&base, "/api/augment/open", r#"{"deck":"choice.md"}"#);

    let resp = post_json(
        &base,
        "/api/augment/generate",
        r#"{"targets":[{"target":"choices"},{"target":"questions"},{"target":"keypoints"}]}"#,
    );
    assert_eq!(200, resp.status);
    poll_until(&base, "/api/augment", |b| {
        b["busy"].is_null()
            && b["queued"].as_array().is_some_and(|q| q.is_empty())
            && b["failed"].as_array().is_some_and(|f| !f.is_empty())
    });

    let args = std::fs::read_to_string(scripts.path().join("args.log")).unwrap();
    let calls: Vec<&str> = args.lines().collect();
    assert_eq!(3, calls.len(), "{args}");
    let first = session_id_after(calls[0], "--session-id");
    assert!(calls[1].contains("--resume"), "{args}");
    let third = session_id_after(calls[2], "--session-id");
    assert_ne!(first, third, "a failed call must not be resumed: {args}");
    let reprime = std::fs::read_to_string(scripts.path().join("prompt-2.log")).unwrap();
    assert!(
        reprime.contains("3 + 3"),
        "the fresh session re-primes the roster: {reprime}"
    );
}

#[test]
fn a_single_target_batch_stays_a_stateless_one_shot() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let fake = fake_conversation_cli(&scripts, &[r#"{"0": "a note"}"#]);
    let (base, _guard) = spawn_full_server(Some(&fake));
    post_json(&base, "/api/augment/open", r#"{"deck":"choice.md"}"#);

    let resp = post_json(
        &base,
        "/api/augment/generate",
        r#"{"targets":[{"target":"notes"}]}"#,
    );
    assert_eq!(200, resp.status);
    poll_until(&base, "/api/augment", |b| {
        b["busy"].is_null() && b["done"].as_array().is_some_and(|d| !d.is_empty())
    });

    let args = std::fs::read_to_string(scripts.path().join("args.log")).unwrap();
    assert!(
        !args.contains("--session-id") && !args.contains("--resume"),
        "one call gains nothing from a session: {args}"
    );
    let prompt = std::fs::read_to_string(scripts.path().join("prompt-0.log")).unwrap();
    assert!(
        prompt.contains("3 + 3"),
        "the one-shot lists its cards: {prompt}"
    );
}

/// A small two-deck workspace written into the test decks dir by the
/// `spawn_full_server_fixture` closure: 2 + 3 cards, so a union open reports 5.
fn write_workspace_fixture(dir: &Path) {
    let ws = dir.join("ws");
    let members = ws.join("decks");
    std::fs::create_dir_all(&members).unwrap();
    std::fs::write(ws.join("alix.toml"), "title = \"WS\"\n").unwrap();
    std::fs::write(
        members.join("m1.md"),
        "---\nformat-version: 1\nid: \"deck-workone\"\n---\n## q1\na1\n<!-- id: card-w1 -->\n## q2\na2\n<!-- id: card-w2 -->\n",
    )
    .unwrap();
    std::fs::write(
        members.join("m2.md"),
        "---\nformat-version: 1\nid: \"deck-worktwo\"\n---\n## q3\na3\n<!-- id: card-w3 -->\n## q4\na4\n<!-- id: card-w4 -->\n## q5\na5\n<!-- id: card-w5 -->\n",
    )
    .unwrap();
}

/// A folder holding a deck but no `alix.toml` manifest. `workspace::has_decks`
/// is still true (it is drillable, `resolve_row` still classifies it as
/// `Resolved::Many` since it has members), but `workspace::is_workspace` is
/// false. This is exactly the row shape the deadline route's
/// `is_workspace(&dir)` guard exists to reject.
fn write_plain_folder_fixture(dir: &Path) {
    let folder = dir.join("plainfolder");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("loose.md"),
        "---\nformat-version: 1\nid: \"deck-loose\"\n---\n## q\na\n<!-- id: card-lq1 -->\n",
    )
    .unwrap();
}

#[test]
fn augment_open_on_a_workspace_unions_member_cards_and_offers_the_icon_row() {
    let (base, _guard) = spawn_full_server_fixture(None, write_workspace_fixture, |_opts| {});

    let resp = post_json(&base, "/api/augment/open", r#"{"deck":"ws"}"#);
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(5, body["cards"], "union of both members: body: {body}");
    let rows = body["rows"].as_array().unwrap();
    let icon = rows
        .iter()
        .find(|r| r["kind"] == "icon")
        .unwrap_or_else(|| panic!("a workspace open must offer the icon row: {body}"));
    assert_eq!(0, icon["covered"], "no assets/icon.* yet: {body}");
    assert_eq!(1, icon["eligible"], "body: {body}");

    // A plain deck's screen must NOT offer the icon target.
    let resp = post_json(&base, "/api/augment/open", r#"{"deck":"sample.md"}"#);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert!(
        body["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["kind"] != "icon"),
        "body: {body}"
    );
}

#[test]
fn icon_target_generates_the_workspace_emblem_with_its_steer() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    // A capturing fake CLI (same pattern as the guidance test above): log the
    // prompt, then reply with a minimal SVG.
    let log = scripts.path().join("prompts.log");
    let reply = scripts.path().join("reply.svg");
    std::fs::write(&reply, r#"<svg viewBox="0 0 24 24"><circle r="8"/></svg>"#).unwrap();
    let fake = scripts.path().join("fake-claude");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\ncat >> {log}\ncat {reply}\n",
            log = log.display(),
            reply = reply.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (base, guard) = spawn_full_server_fixture(Some(&fake), write_workspace_fixture, |_opts| {});
    post_json(&base, "/api/augment/open", r#"{"deck":"ws"}"#);

    let resp = post_json(
        &base,
        "/api/augment/generate",
        r#"{"targets":[{"target":"icon","with":"a compass rose"}]}"#,
    );
    assert_eq!(200, resp.status);
    let body = poll_until(&base, "/api/augment", |b| {
        b["busy"].is_null() && b["queued"].as_array().is_some_and(|q| q.is_empty())
    });

    assert!(
        body["done"].as_array().unwrap().iter().any(|t| t == "icon"),
        "body: {body}"
    );
    let icon_path = guard.dir.path().join("ws/assets/icon.svg");
    assert!(
        icon_path.exists(),
        "the emblem was written to the workspace"
    );
    let icon_row = body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["kind"] == "icon")
        .unwrap()
        .clone();
    assert_eq!(1, icon_row["covered"], "coverage sees the new file: {body}");
    let captured = std::fs::read_to_string(&log).unwrap();
    assert!(
        captured.contains("a compass rose"),
        "the icon prompt must carry the card's steer: {captured}"
    );
}

// ── Exam ────────────────────────────────────────────────────────────────

#[test]
fn post_api_exam_close_returns_the_picker_state_dto() {
    let (base, _guard) = spawn_full_server(None);

    let resp = post_json(&base, "/api/exam/close", "{}");

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("review", body["kind"], "body: {body}");
    assert_eq!("select", body["phase"], "body: {body}");
}

#[test]
fn post_api_exam_start_with_an_unknown_deck_yields_400() {
    let (base, _guard) = spawn_full_server(None);

    let resp = post_json(&base, "/api/exam/start", r#"{"deck":"nope.md"}"#);

    assert_eq!(400, resp.status);
}

#[test]
fn post_api_exam_start_on_each_deck_with_no_exam_yields_409() {
    let (base, _guard) = spawn_full_server_fixture(
        None,
        |dir| {
            write_sourced_member(
                dir,
                "sourcedtrace.md",
                "---\nformat-version: 1\nid: \"deck-sourcedtrace\"\ntrace: how it works\n---\n\
                 ## hop\nstep\n<!-- id: card-st1 -->\n",
                &[("tracesource.txt", "a step.\n", &[])],
            );
        },
        |_| {},
    );

    for deck in ["sample.md", "trace.md", "examws/sourcedtrace.md"] {
        let resp = post_json(
            &base,
            "/api/exam/start",
            &serde_json::json!({ "deck": deck }).to_string(),
        );
        assert_eq!(409, resp.status, "{deck}");
    }
}

#[test]
fn get_api_exam_with_no_active_sitting_yields_409() {
    let (base, _guard) = spawn_full_server(None);

    let resp = http(&base, "GET", "/api/exam", &[], &[]);

    assert_eq!(409, resp.status);
}

#[test]
fn exam_grade_on_a_fact_deck_walks_from_answering_to_a_passing_result_via_the_fake_backend() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let grades_path = scripts.path().join("grades");
    std::fs::write(
        &grades_path,
        r#"{"grades":[{"verdict":"pass","feedback":"good","missed":[]}]}"#,
    )
    .unwrap();
    let fake = branching_exam_cli(scripts.path(), &grades_path);
    let (base, _guard) = spawn_full_server_fixture(Some(&fake), write_exam_deck_fixture, |_| {});
    prepare_exam(&base, r#"{"deck":"examws/examdeck.md"}"#);
    post_json(&base, "/api/exam/start", r#"{"deck":"examws/examdeck.md"}"#);
    poll_until(&base, "/api/exam", |b| b["phase"] == "answering");

    let resp = post_json(&base, "/api/exam/grade", r#"{"text":"a1"}"#);

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("grading", body["phase"], "body: {body}");

    let body = poll_until(&base, "/api/exam", |b| b["phase"] != "grading");

    assert_eq!("results", body["phase"], "body: {body}");
    assert_eq!(true, body["topics"][0]["pass"], "body: {body}");
    let grades = body["grades"].as_array().unwrap();
    assert_eq!(1, grades.len(), "body: {body}");
    assert_eq!("PASS", grades[0]["verdict"], "body: {body}");
}

/// Coverage round from the mutation gate: /api/remove had no effective
/// end-to-end test (deleting its whole match arm survived the suite).
#[test]
fn remove_drops_the_current_card_from_the_session_and_the_deck_file() {
    let (base, guard) = spawn_test_server();
    select_fixture(&base);
    let state = http(&base, "GET", "/api/state", &[], &[]);
    let before: serde_json::Value = serde_json::from_slice(&state.body).unwrap();
    let front = before["card"]["front"].as_str().unwrap().to_string();

    let resp = post_gated(&base, "/api/remove", "{}");
    assert_eq!(200, resp.status);
    let after: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_ne!(
        front, after["card"]["front"],
        "the session moved on: {after}"
    );
    let deck = std::fs::read_to_string(guard.dir().join("sample.md")).unwrap();
    assert!(
        !deck.contains(&front),
        "the removed card must leave the deck file: {deck}"
    );
}

#[test]
fn remove_refuses_and_keeps_the_card_when_the_deck_changed_on_disk() {
    let (base, guard) = spawn_test_server();
    select_fixture(&base);
    let state = http(&base, "GET", "/api/state", &[], &[]);
    let before: serde_json::Value = serde_json::from_slice(&state.body).unwrap();
    let front = before["card"]["front"].as_str().unwrap().to_string();

    let deck_path = guard.dir().join("sample.md");
    let edited = format!(
        "{}\n## edited while reviewing\nan answer\n",
        std::fs::read_to_string(&deck_path).unwrap()
    );
    std::fs::write(&deck_path, &edited).unwrap();

    let resp = post_gated(&base, "/api/remove", "{}");
    assert_eq!(200, resp.status);
    let after: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();

    assert!(
        after["save_error"].is_string(),
        "the conflict reaches the learner rather than warning to stderr: {after}"
    );
    assert_eq!(
        front, after["card"]["front"],
        "the card stays in the sitting, so its progress was never dropped: {after}"
    );
    let deck = std::fs::read_to_string(&deck_path).unwrap();
    assert!(
        deck.contains("## edited while reviewing"),
        "the editor's save survives: {deck}"
    );
    assert!(
        deck.contains(&front),
        "and the card is still authored, so nothing was half-removed: {deck}"
    );
}

fn strings_under(value: &serde_json::Value, skip: &[&str], out: &mut Vec<String>) {
    match value {
        serde_json::Value::String(text) => out.push(text.clone()),
        serde_json::Value::Array(items) => {
            for item in items {
                strings_under(item, skip, out);
            }
        }
        serde_json::Value::Object(fields) => {
            for (key, item) in fields {
                if !skip.contains(&key.as_str()) {
                    strings_under(item, skip, out);
                }
            }
        }
        _ => {}
    }
}

#[test]
fn a_blank_card_is_served_with_its_masked_front_and_no_hidden_text_before_reveal() {
    let (base, _guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        std::fs::write(
            dir.join("cloze.md"),
            "---\nformat-version: 1\nid: \"deck-regionfixture0000000000\"\n---\n\n## The lunate sits beside the hamate\n<!-- blank: span hidden=\"lunate\" b:a1b2c3 -->\n<!-- blank: span hidden=\"hamate\" b:d4e5f6 -->\n<!-- id: card-regionfixture000000000000 -->\n",
        )
        .unwrap();
    });
    post_json(&base, "/api/select", r#"{"deck":"cloze.md"}"#);

    let state = http(&base, "GET", "/api/state", &[], &[]);
    let body: serde_json::Value = serde_json::from_slice(&state.body).unwrap();
    let card = &body["card"];
    let hidden = card["back"][0].as_str().expect("the asked span");
    let front = card["front"].as_str().expect("a front");
    assert_eq!(
        front,
        if hidden == "lunate" {
            "The ⍰ sits beside the ⬚"
        } else {
            "The ⬚ sits beside the ⍰"
        },
        "the front is the masked heading: {body}"
    );
    let mut shown = Vec::new();
    strings_under(
        card,
        &[
            "back",
            "back_runs",
            "back_units",
            "answer_steps",
            "front_steps",
            "note",
        ],
        &mut shown,
    );
    assert!(
        shown.iter().all(|text| !text.contains(hidden)),
        "no pre-reveal field carries {hidden:?}: {body}"
    );
    assert!(
        card.get("context_leads").is_none() && card.get("context_units").is_none(),
        "{body}"
    );
    let steps = card["front_steps"].as_array().expect("front steps");
    assert_eq!(1, steps.len(), "one step per own blank: {body}");
    assert!(
        steps[0]["front_runs"]
            .as_array()
            .expect("runs")
            .iter()
            .any(|run| run["answer"] == true && run["text"] == hidden),
        "the revealed step fills the asked span as an answer run: {body}"
    );
    assert!(
        !steps[0]["front"].as_str().unwrap_or_default().contains('⍱'),
        "the fill marker never reaches a plain string: {body}"
    );
}

/// The sixteenth review pass's P1, at the user's own route: removing a
/// REGION card deletes exactly its directive line; the block's heading,
/// divider, and answer stay in the file for the re-exposed plain card.
#[test]
fn removing_a_region_card_via_the_api_keeps_the_parent_block() {
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        std::fs::write(
            dir.join("regions.md"),
            "---\nformat-version: 1\nid: \"deck-regionfixture0000000000\"\n---\n\n## anatomy\n![](hand.png)\n<!-- blank: rect x=1 y=1 width=2 height=2 hidden=\"lunate\" b:a1b2c3 -->\n> [!NOTE]\n> carpals\n<!-- id: card-regionfixture000000000000 -->\n",
        )
        .unwrap();
    });
    post_json(&base, "/api/select", r#"{"deck":"regions.md"}"#);

    let state = http(&base, "GET", "/api/state", &[], &[]);
    let body: serde_json::Value = serde_json::from_slice(&state.body).unwrap();
    assert_eq!(
        "anatomy", body["card"]["front"],
        "the template's region card serves first and shares the block front: {body}"
    );
    let removed_region_id = body["card"]["id"].as_str().unwrap().to_string();
    assert_eq!(
        "card-regionfixture000000000000-ba1b2c3", removed_region_id,
        "the only card is the region card: no plain card exists beside a template: {body}"
    );

    let resp = post_gated(&base, "/api/remove", "{}");
    assert_eq!(200, resp.status);
    let removed: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(
        false, removed["can_restart"],
        "the removed region must not make the done screen offer a new sitting: {removed}"
    );
    let deck = std::fs::read_to_string(guard.dir().join("regions.md")).unwrap();
    assert!(
        !deck.contains("blank:"),
        "the directive line is gone: {deck}"
    );
    assert!(
        deck.contains("> carpals"),
        "the parent's note survives: {deck}"
    );
    assert!(
        deck.contains("## anatomy"),
        "the parent card survives: {deck}"
    );

    let resp = post_gated(&base, "/api/restart", "{}");
    assert_eq!(200, resp.status);
    let restarted: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_ne!(
        Some(removed_region_id.as_str()),
        restarted["card"]["id"].as_str(),
        "an explicit restart must not resurrect the removed region: {restarted}"
    );
}

/// distinguishing status is 409 (no active sitting), never the 404 a
/// deleted arm would produce.
#[test]
fn exam_answer_and_remediate_arms_exist_without_a_sitting() {
    let (base, _guard) = spawn_test_server();
    let resp = post_json(&base, "/api/exam/answer", r#"{"text":"x"}"#);
    assert_eq!(409, resp.status);
    let resp = post_json(&base, "/api/exam/remediate", "{}");
    assert_eq!(409, resp.status);
}

/// The exam answer arm, in-flow: setting the text before grading reaches
/// the sitting (the graded answer is the one set here).
#[test]
fn exam_answer_sets_the_text_the_grade_submits() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let grades_path = scripts.path().join("grades");
    std::fs::write(
        &grades_path,
        r#"{"grades":[{"verdict":"pass","feedback":"good","missed":[]}]}"#,
    )
    .unwrap();
    let fake = branching_exam_cli(scripts.path(), &grades_path);
    let (base, _guard) = spawn_full_server_fixture(Some(&fake), write_exam_deck_fixture, |_| {});
    prepare_exam(&base, r#"{"deck":"examws/examdeck.md"}"#);
    post_json(&base, "/api/exam/start", r#"{"deck":"examws/examdeck.md"}"#);
    poll_until(&base, "/api/exam", |b| b["phase"] == "answering");

    let resp = post_json(&base, "/api/exam/answer", r#"{"text":"my answer"}"#);
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("answering", body["phase"], "body: {body}");
    assert_eq!("my answer", body["answer"], "body: {body}");

    let resp = post_json(&base, "/api/exam/grade", r#"{"text":"my answer"}"#);
    assert_eq!(200, resp.status);
    let body = poll_until(&base, "/api/exam", |b| b["phase"] != "grading");
    assert_eq!("results", body["phase"], "body: {body}");
}

/// An exam is generated ahead, survives leaving, and is used up by grading;
/// a change to its material makes it stale.
fn deck_row_flag(base: &str, name: &str, key: &str) -> Option<bool> {
    fn find<'a>(value: &'a serde_json::Value, name: &str) -> Option<&'a serde_json::Value> {
        match value {
            serde_json::Value::Object(map) if map.get("name").is_some_and(|n| n == name) => {
                Some(value)
            }
            serde_json::Value::Object(map) => map.values().find_map(|v| find(v, name)),
            serde_json::Value::Array(items) => items.iter().find_map(|v| find(v, name)),
            _ => None,
        }
    }
    let response = http(base, "GET", "/api/decks", &[], &[]);
    let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    find(&body, name).and_then(|row| row[key].as_bool())
}

#[test]
fn a_prepared_exam_resumes_after_leaving_is_used_up_by_grading_and_goes_stale_with_its_material() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let grades_path = scripts.path().join("grades");
    std::fs::write(
        &grades_path,
        r#"{"grades":[{"verdict":"fail","feedback":"no","missed":["p1"]}]}"#,
    )
    .unwrap();
    let fake = branching_exam_cli(scripts.path(), &grades_path);
    let (base, guard) = spawn_full_server_fixture(Some(&fake), write_exam_deck_fixture, |_| {});
    let exam_dir = private_state_root(&guard.dir().join(EXAM_WS)).join("exam");
    let start = || post_json(&base, "/api/exam/start", r#"{"deck":"examws/examdeck.md"}"#);

    assert_eq!(
        409,
        start().status,
        "step 1: nothing to take before generating"
    );
    prepare_exam(&base, r#"{"deck":"examws/examdeck.md"}"#);
    assert!(
        exam_dir.join("deck-examdeck.prepared.json").exists()
            && exam_dir.join("deck-examdeck.json").exists(),
        "step 2: the prepared exam and the idea list land in the store"
    );
    assert_eq!(
        Some(true),
        deck_row_flag(&base, "examws/examdeck.md", "exam_prepared"),
        "step 2: the deck row offers the exam to take"
    );
    let again = post_json(
        &base,
        "/api/exam/generate",
        r#"{"deck":"examws/examdeck.md"}"#,
    );
    assert_eq!(
        409, again.status,
        "step 2: a ready exam is taken, not generated again"
    );
    let left = post_json(
        &base,
        "/api/exam/generate/cancel",
        r#"{"deck":"examws/examdeck.md"}"#,
    );
    assert_eq!(
        (200, serde_json::json!([])),
        (
            left.status,
            serde_json::from_slice::<serde_json::Value>(&left.body).unwrap()["jobs"].clone()
        ),
        "step 2: cancel drops the finished job and returns the jobs left"
    );
    assert!(
        exam_dir.join("deck-examdeck.prepared.json").exists(),
        "step 2: dropping the job keeps the exam it wrote"
    );

    let resp = start();
    assert_eq!(200, resp.status, "step 3: start");
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(
        "answering", body["phase"],
        "step 3: no generating phase: {body}"
    );
    assert_eq!(
        false, body["answer_locked"],
        "step 3: a fresh question is open: {body}"
    );
    post_json(&base, "/api/exam/answer", r#"{"text":"kept answer"}"#);
    post_json(&base, "/api/exam/close", "{}");
    let resumed: serde_json::Value = serde_json::from_slice(&start().body).unwrap();
    assert_eq!(
        "kept answer", resumed["answer"],
        "step 4: the answer survives leaving: {resumed}"
    );
    assert_eq!(
        true, resumed["answer_locked"],
        "step 4: an answer given before leaving is locked: {resumed}"
    );

    post_json(&base, "/api/exam/grade", r#"{"text":"kept answer"}"#);
    poll_until(&base, "/api/exam", |b| b["phase"] == "results");
    assert!(
        !exam_dir.join("deck-examdeck.prepared.json").exists(),
        "step 5: grading uses the prepared exam up"
    );
    assert_eq!(
        Some(false),
        deck_row_flag(&base, "examws/examdeck.md", "exam_prepared"),
        "step 5: the deck row does not offer it"
    );
    let ideas: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(exam_dir.join("deck-examdeck.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        false, ideas["topics"]["deck-examdeck"]["ideas"][0]["last_test_passed"],
        "step 5: the asked idea is recorded as failed under its topic id: {ideas}"
    );
    post_json(&base, "/api/exam/close", "{}");
    assert_eq!(
        409,
        start().status,
        "step 5: a graded exam cannot be taken twice"
    );

    let deck_path = guard.dir().join("examws/decks/examdeck.md");
    let text = std::fs::read_to_string(&deck_path).unwrap();
    std::fs::write(
        &deck_path,
        format!("{text}\n# B\n<!-- id: topic-sb -->\n\n## b\n2\n<!-- id: card-e2 -->\n"),
    )
    .unwrap();
    let live = guard.dir().join("examlive");
    std::fs::write(live.join("bsource.txt"), "b is a concept.\n").unwrap();
    alix::sources::commands::add(
        alix::sources::commands::AddRequest {
            deck: &deck_path,
            files: vec![live.join("bsource.txt")],
            root: None,
            key: Some("src".to_string()),
            topics: vec!["topic-sb".to_string()],
        },
        &alix::config::ExamConfig::default(),
    )
    .unwrap();
    std::fs::write(&grades_path, r#"{"grades":[{"verdict":"fail","feedback":"no","missed":["p1"]},{"verdict":"fail","feedback":"no","missed":["p1"]}]}"#).unwrap();
    prepare_exam(&base, r#"{"deck":"examws/examdeck.md"}"#);
    let prepared_topics = || -> Vec<String> {
        let prepared: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(exam_dir.join("deck-examdeck.prepared.json")).unwrap(),
        )
        .unwrap();
        prepared["questions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|q| q["topic"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(
        vec!["deck-examdeck", "topic-sb"],
        prepared_topics(),
        "step 6: one question per sourced topic"
    );
    let calls_before = std::fs::read_to_string(scripts.path().join("topics.log")).unwrap();

    std::fs::write(live.join("bsource.txt"), "b changed.\n").unwrap();
    alix::sources::commands::update(
        &deck_path,
        &alix::sources::source_id(b"b is a concept.\n"),
        &live.join("bsource.txt"),
        None,
        false,
        &alix::config::ExamConfig::default(),
    )
    .unwrap();
    assert_eq!(
        409,
        start().status,
        "step 6: re-freezing one topic's source makes the prepared exam stale"
    );
    assert_eq!(
        vec!["deck-examdeck", "topic-sb"],
        prepared_topics(),
        "step 6: the stale exam is kept, with the other topic's question"
    );
    assert_eq!(
        Some(false),
        deck_row_flag(&base, "examws/examdeck.md", "exam_prepared"),
        "step 6: the deck row offers Generate again"
    );
    prepare_exam(&base, r#"{"deck":"examws/examdeck.md"}"#);
    let calls_after = std::fs::read_to_string(scripts.path().join("topics.log")).unwrap();
    assert_eq!(
        "Topic: B\nTopic: B\n",
        &calls_after[calls_before.len()..],
        "step 6: only the re-frozen topic is listed and asked again"
    );
    assert_eq!(
        Some(true),
        deck_row_flag(&base, "examws/examdeck.md", "exam_prepared"),
        "step 6: the regenerated exam is current"
    );

    std::fs::write(exam_dir.join("deck-examdeck.prepared.json"), "{").unwrap();
    assert_eq!(
        409,
        start().status,
        "step 7: an unreadable exam cannot be taken"
    );
    assert_eq!(
        Some(false),
        deck_row_flag(&base, "examws/examdeck.md", "exam_prepared"),
        "step 7: the unreadable exam is removed, so Generate exam is offered again"
    );

    let prepared_path = exam_dir.join("deck-examdeck.prepared.json");
    std::fs::create_dir(&prepared_path).unwrap();
    assert_eq!(
        409,
        start().status,
        "step 8: an unreadable prepared path cannot be taken"
    );
    assert_eq!(
        Some(false),
        deck_row_flag(&base, "examws/examdeck.md", "exam_prepared"),
        "step 8: the picker offers Generate for a non-file prepared path"
    );
    let retry = post_json(
        &base,
        "/api/exam/generate",
        r#"{"deck":"examws/examdeck.md"}"#,
    );
    assert_eq!(
        200, retry.status,
        "step 8: cleanup must not leave an unreadable path blocking regeneration"
    );
}

#[test]
fn every_preparing_reply_carries_the_full_job_list_and_a_sequence_above_the_reply_before_it() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let grades_path = scripts.path().join("grades");
    std::fs::write(&grades_path, r#"{"grades":[]}"#).unwrap();
    let fake = branching_exam_cli(scripts.path(), &grades_path);
    let (base, _guard) = spawn_full_server_fixture(Some(&fake), write_exam_deck_fixture, |_| {});
    let deck = r#"{"deck":"examws/examdeck.md"}"#;
    let replies = [
        ("generate", post_json(&base, "/api/exam/generate", deck)),
        ("list", http(&base, "GET", "/api/exam/preparing", &[], &[])),
        (
            "cancel",
            post_json(&base, "/api/exam/generate/cancel", deck),
        ),
        ("list", http(&base, "GET", "/api/exam/preparing", &[], &[])),
    ];
    let mut previous = 0;
    for (step, resp) in replies {
        let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(200, resp.status, "{step}: {body}");
        let sequence = body["sequence"].as_u64().unwrap_or(0);
        assert!(
            sequence > previous,
            "{step}: sequence {sequence} must exceed {previous}: {body}"
        );
        assert!(body["jobs"].is_array(), "{step}: the full job list: {body}");
        previous = sequence;
    }
}

#[test]
fn a_prepared_exam_is_not_consumed_when_its_idea_history_cannot_be_saved() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let grades_path = scripts.path().join("grades");
    std::fs::write(
        &grades_path,
        r#"{"grades":[{"verdict":"pass","feedback":"ok","missed":[]}]}"#,
    )
    .unwrap();
    let fake = branching_exam_cli(scripts.path(), &grades_path);
    let (base, guard) = spawn_full_server_fixture(Some(&fake), write_exam_deck_fixture, |_| {});
    prepare_exam(&base, r#"{"deck":"examws/examdeck.md"}"#);
    let exam_dir = private_state_root(&guard.dir().join(EXAM_WS)).join("exam");
    let ideas = exam_dir.join("deck-examdeck.json");
    let prepared = exam_dir.join("deck-examdeck.prepared.json");

    let resp = post_json(&base, "/api/exam/start", r#"{"deck":"examws/examdeck.md"}"#);
    assert_eq!(200, resp.status);
    let resp = post_json(&base, "/api/exam/grade", r#"{"text":"answer"}"#);
    assert_eq!(200, resp.status);

    std::fs::remove_file(&ideas).unwrap();
    std::fs::create_dir(&ideas).unwrap();
    let body = poll_until(&base, "/api/exam", |b| b["phase"] == "results");
    assert_eq!("results", body["phase"], "body: {body}");
    assert!(
        prepared.exists(),
        "the prepared exam must remain retryable until its idea history is durable"
    );
}

#[test]
fn closing_results_retries_a_repaired_idea_save_and_consumes_the_prepared_exam() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let grades_path = scripts.path().join("grades");
    std::fs::write(
        &grades_path,
        r#"{"grades":[{"verdict":"pass","feedback":"ok","missed":[]}]}"#,
    )
    .unwrap();
    let fake = branching_exam_cli(scripts.path(), &grades_path);
    let (base, guard) = spawn_full_server_fixture(Some(&fake), write_exam_deck_fixture, |_| {});
    prepare_exam(&base, r#"{"deck":"examws/examdeck.md"}"#);
    let exam_dir = private_state_root(&guard.dir().join(EXAM_WS)).join("exam");
    let ideas = exam_dir.join("deck-examdeck.json");
    let prepared = exam_dir.join("deck-examdeck.prepared.json");

    let resp = post_json(&base, "/api/exam/start", r#"{"deck":"examws/examdeck.md"}"#);
    assert_eq!(200, resp.status);
    let resp = post_json(&base, "/api/exam/grade", r#"{"text":"answer"}"#);
    assert_eq!(200, resp.status);

    std::fs::remove_file(&ideas).unwrap();
    std::fs::create_dir(&ideas).unwrap();
    let body = poll_until(&base, "/api/exam", |b| b["phase"] == "results");
    assert_eq!("results", body["phase"], "body: {body}");
    std::fs::remove_dir(&ideas).unwrap();

    let resp = post_json(&base, "/api/exam/close", "{}");
    assert_eq!(200, resp.status);
    let ideas_saved = ideas.is_file();
    let prepared_exists = prepared.exists();
    assert!(
        ideas_saved && !prepared_exists,
        "closing after repair must retry the idea save and consume the prepared exam: \
         ideas_saved={ideas_saved}, prepared_exists={prepared_exists}"
    );
}

#[test]
fn starting_a_review_retries_a_repaired_idea_save_and_consumes_the_prepared_exam() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let grades_path = scripts.path().join("grades");
    std::fs::write(
        &grades_path,
        r#"{"grades":[{"verdict":"pass","feedback":"ok","missed":[]}]}"#,
    )
    .unwrap();
    let fake = branching_exam_cli(scripts.path(), &grades_path);
    let (base, guard) = spawn_full_server_fixture(Some(&fake), write_exam_deck_fixture, |_| {});
    prepare_exam(&base, r#"{"deck":"examws/examdeck.md"}"#);
    let exam_dir = private_state_root(&guard.dir().join(EXAM_WS)).join("exam");
    let ideas = exam_dir.join("deck-examdeck.json");
    let prepared = exam_dir.join("deck-examdeck.prepared.json");

    let resp = post_json(&base, "/api/exam/start", r#"{"deck":"examws/examdeck.md"}"#);
    assert_eq!(200, resp.status);
    let resp = post_json(&base, "/api/exam/grade", r#"{"text":"answer"}"#);
    assert_eq!(200, resp.status);

    std::fs::remove_file(&ideas).unwrap();
    std::fs::create_dir(&ideas).unwrap();
    let body = poll_until(&base, "/api/exam", |b| b["phase"] == "results");
    assert_eq!("results", body["phase"], "body: {body}");
    std::fs::remove_dir(&ideas).unwrap();

    let resp = post_json(&base, "/api/select", r#"{"deck":"sample.md"}"#);
    assert_eq!(200, resp.status);
    let ideas_saved = ideas.is_file();
    let prepared_exists = prepared.exists();
    assert!(
        ideas_saved && !prepared_exists,
        "starting a review after repair must retry the idea save and consume the prepared exam: \
         ideas_saved={ideas_saved}, prepared_exists={prepared_exists}"
    );
}

#[test]
fn starting_trace_browse_and_walk_retry_a_repaired_idea_save() {
    let _lock = exec_lock();
    for (label, endpoint, body) in [
        ("trace", "/api/select", r#"{"deck":"trace.md"}"#),
        ("browse", "/api/browse", r#"{"deck":"sample.md"}"#),
        ("walk", "/api/walk", r#"{"deck":"walk.md"}"#),
    ] {
        let scripts = TempDir::new().unwrap();
        let grades_path = scripts.path().join("grades");
        std::fs::write(
            &grades_path,
            r#"{"grades":[{"verdict":"pass","feedback":"ok","missed":[]}]}"#,
        )
        .unwrap();
        let fake = branching_exam_cli(scripts.path(), &grades_path);
        let (base, guard) = spawn_full_server_fixture(
            Some(&fake),
            |dir| {
                write_exam_deck_fixture(dir);
                std::fs::write(
                    dir.join("walk.md"),
                    "---\nformat-version: 1\nid: \"deck-walk\"\n---\n## w\na\n<!-- id: card-w -->\n",
                )
                .unwrap();
            },
            |_| {},
        );
        prepare_exam(&base, r#"{"deck":"examws/examdeck.md"}"#);
        let exam_dir = private_state_root(&guard.dir().join(EXAM_WS)).join("exam");
        let ideas = exam_dir.join("deck-examdeck.json");
        let prepared = exam_dir.join("deck-examdeck.prepared.json");
        assert_eq!(
            200,
            post_json(&base, "/api/exam/start", r#"{"deck":"examws/examdeck.md"}"#).status
        );
        assert_eq!(
            200,
            post_json(&base, "/api/exam/grade", r#"{"text":"answer"}"#).status
        );
        std::fs::remove_file(&ideas).unwrap();
        std::fs::create_dir(&ideas).unwrap();
        poll_until(&base, "/api/exam", |b| b["phase"] == "results");
        std::fs::remove_dir(&ideas).unwrap();

        let resp = post_json(&base, endpoint, body);
        assert_eq!(200, resp.status, "{label}");
        assert!(
            ideas.is_file() && !prepared.exists(),
            "{label} must settle the repaired exam: ideas_saved={}, prepared_exists={}",
            ideas.is_file(),
            prepared.exists()
        );
    }
}

/// The web generate flow end to end: start answers a generating phase, the
/// poll settles, the deck lands in the destination, close frees the slot
/// (a later poll is 409), and the new deck resolves by name.
#[test]
fn generate_lands_the_deck_then_close_frees_the_slot() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let fake = fake_reply(
        scripts.path(),
        "---\ntitle: Generated\n---\n## q1\na1\n\n## q2\na2\n",
    );
    let (base, guard) = spawn_full_server(Some(&fake));

    let resp = post_json(
        &base,
        "/api/generate",
        r#"{"url":"https://example.org/article"}"#,
    );
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("generating", body["phase"], "body: {body}");

    let body = poll_until(&base, "/api/generate", |b| b["phase"] != "generating");
    assert_eq!("done", body["phase"], "body: {body}");
    let deck = body["deck"].as_str().expect("landed deck name").to_string();
    assert!(
        guard.dir().join("decks").join(&deck).exists() || guard.dir().join(&deck).exists(),
        "the generated deck landed: {deck}"
    );

    let resp = post_json(&base, "/api/generate/close", "{}");
    assert_eq!(200, resp.status);
    let resp = http(&base, "GET", "/api/generate", &[], &[]);
    assert_eq!(409, resp.status, "the closed slot polls as 409");
}

#[test]
fn law_review_server_generate_routes_preserve_nonempty_guidance() {
    let _lock = exec_lock();
    let reply = "---\nlink: https://example.org\n---\n## Q\nA\n";
    let guidance = "  focus on boundary identity  ";
    let expected = "Additional instructions:\nfocus on boundary identity";

    {
        let scripts = TempDir::new().unwrap();
        let (fake, prompt) = fake_reply_capturing_prompt(scripts.path(), reply);
        let (base, _guard) = spawn_full_server(Some(&fake));
        let response = post_json(
            &base,
            "/api/generate",
            &format!(
                r#"{{"url":"https://example.org/local","guidance":{guidance}}}"#,
                guidance = serde_json::to_string(guidance).unwrap()
            ),
        );
        assert_eq!(200, response.status);
        let body = poll_until(&base, "/api/generate", |body| body["phase"] != "generating");
        assert_eq!("done", body["phase"], "body: {body}");
        let captured = std::fs::read_to_string(prompt).unwrap();
        assert!(
            captured.contains(expected),
            "local generation must preserve its nonempty guidance: {captured}"
        );
    }

    {
        let scripts = TempDir::new().unwrap();
        let (fake, prompt) = fake_reply_capturing_prompt(scripts.path(), reply);
        let (base, _guard) = spawn_full_server(Some(&fake));
        let response = post_json(
            &base,
            "/api/remote/generate",
            &format!(
                r#"{{"url":"https://example.org/remote","guidance":{guidance}}}"#,
                guidance = serde_json::to_string(guidance).unwrap()
            ),
        );
        assert_eq!(200, response.status);
        let body = poll_until(&base, "/api/remote/generate", |body| {
            body["phase"] != "generating"
        });
        assert_eq!("done", body["phase"], "body: {body}");
        let captured = std::fs::read_to_string(prompt).unwrap();
        assert!(
            captured.contains(expected),
            "remote generation must preserve its nonempty guidance: {captured}"
        );
    }
}

fn exact_length_zip(target: usize) -> Vec<u8> {
    fn build(content_len: usize, capacity: usize) -> Vec<u8> {
        let cursor = Cursor::new(Vec::with_capacity(capacity));
        let mut writer = zip::ZipWriter::new(cursor);
        let options = zip::write::FileOptions::<()>::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer.start_file("payload.bin", options).unwrap();
        std::io::copy(
            &mut std::io::repeat(0).take(content_len as u64),
            &mut writer,
        )
        .unwrap();
        writer.finish().unwrap().into_inner()
    }

    let overhead = build(0, 0).len();
    assert!(target >= overhead);
    let bytes = build(target - overhead, target);
    assert_eq!(target, bytes.len(), "the ZIP fixture must hit the boundary");
    bytes
}

#[test]
fn law_review_server_receive_zip_accepts_the_exact_fifty_mebibyte_boundary() {
    const RECEIVE_ZIP_BODY_CAP: usize = 50 * 1024 * 1024;

    let (base, guard) = spawn_test_server();
    let archive = exact_length_zip(RECEIVE_ZIP_BODY_CAP);

    let response = http(
        &base,
        "POST",
        "/api/receive/zip",
        &[("Content-Type", "application/zip")],
        &archive,
    );

    assert_eq!(200, response.status, "the exact cap remains admissible");
    let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    assert_eq!("done", body["phase"], "body: {body}");
    assert_eq!(RECEIVE_ZIP_BODY_CAP, archive.len());
    assert!(guard.dir().join("payload.bin").is_file());
}

/// share/zip produces a real zip of the staged decks, and receive/zip lands
/// it back: the round trip that covers both archive arms.
#[test]
fn share_zip_roundtrips_through_receive_zip() {
    let (base, guard) = spawn_test_server();

    let resp = http(&base, "GET", "/api/share/zip", &[], &[]);
    assert_eq!(200, resp.status);
    assert_eq!(Some("application/zip"), resp.header("Content-Type"));
    assert!(resp.body.len() > 4, "a non-empty archive");
    assert_eq!(&resp.body[..2], b"PK", "a zip magic header");

    let inbox = guard.dir().join("inbox");
    std::fs::create_dir(&inbox).unwrap();
    std::fs::write(inbox.join("alix.toml"), "title = \"Inbox\"\n").unwrap();
    let resp = http(
        &base,
        "POST",
        "/api/receive/zip?dest=inbox",
        &[("Content-Type", "application/zip")],
        &resp.body,
    );
    assert_eq!(
        200,
        resp.status,
        "{:?}",
        String::from_utf8_lossy(&resp.body)
    );
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("done", body["phase"], "body: {body}");
}

#[cfg(unix)]
fn zip_with_symlink(path: &std::path::Path, entries: &[(&str, &str)], link: (&str, &str)) {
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

/// The web landing is a third route into `land_received`, and the sanitizer it
/// runs deletes by name, so a link the sender chose would delete in the link's
/// target rather than in the archive.
#[cfg(unix)]
#[test]
fn receiving_a_zip_that_carries_a_link_is_refused_and_deletes_nothing() {
    let (base, guard) = spawn_test_server();
    let inbox = guard.dir().join("inbox");
    std::fs::create_dir(&inbox).unwrap();
    std::fs::write(inbox.join("alix.toml"), "title = \"Inbox\"\n").unwrap();

    for (shape, entries, link_name) in [
        ("the whole payload is a link", &[][..], "shared-decks"),
        (
            "a link inside the folder",
            &[("shared-decks/decks/ok.md", FIXTURE_DECK)][..],
            "shared-decks/decks/escape",
        ),
    ] {
        let elsewhere = guard.dir().join(format!("elsewhere-{}", link_name.len()));
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("recent.json"), "[]").unwrap();
        let archive = guard.dir().join("payload.zip");
        zip_with_symlink(&archive, entries, (link_name, elsewhere.to_str().unwrap()));
        let bytes = std::fs::read(&archive).unwrap();

        let resp = http(
            &base,
            "POST",
            "/api/receive/zip?dest=inbox",
            &[("Content-Type", "application/zip")],
            &bytes,
        );

        assert_eq!(
            400,
            resp.status,
            "{shape}: landing must be refused, body: {}",
            String::from_utf8_lossy(&resp.body)
        );
        assert!(
            elsewhere.join("recent.json").exists(),
            "{shape}: the sanitizer must not reach through the link"
        );
        assert!(
            !inbox.join("decks/shared-decks").exists(),
            "{shape}: nothing lands when the archive carries a link"
        );
    }
}

#[test]
fn bug_report_download_is_token_guarded_private_and_identical_to_the_library_bundle() {
    let (base, guard) = spawn_test_server_with("secret");

    let unauthorized = http_without_token(&base, "GET", "/api/bug-report", &[], &[]);
    assert_eq!(401, unauthorized.status);

    let response = http(
        &base,
        "GET",
        "/api/bug-report",
        &[("Authorization", "Bearer secret")],
        &[],
    );
    assert_eq!(200, response.status);
    assert_eq!(Some("application/zip"), response.header("Content-Type"));
    assert_eq!(Some("no-store"), response.header("Cache-Control"));
    let disposition = response
        .header("Content-Disposition")
        .expect("the download names its archive");
    let filename = disposition
        .strip_prefix("attachment; filename=\"")
        .and_then(|value| value.strip_suffix('"'))
        .expect("a quoted download filename");
    let timestamp = filename
        .strip_prefix(&format!("alix-bug-report-{}-", alix::VERSION))
        .and_then(|value| value.strip_suffix(".zip"))
        .expect("the frozen report filename");
    let now_ms = chrono::NaiveDateTime::parse_from_str(timestamp, "%Y%m%dT%H%M%SZ")
        .unwrap()
        .and_utc()
        .timestamp_millis() as u64;

    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&response.body)).unwrap();
    let mut combined = String::new();
    for index in 0..archive.len() {
        use std::io::Read;
        let mut entry = archive.by_index(index).unwrap();
        entry.read_to_string(&mut combined).unwrap();
    }
    assert!(!combined.contains("secret"), "{combined}");
    assert!(!combined.contains("2 + 2"), "{combined}");
    assert!(!combined.contains("## 3 + 3"), "{combined}");

    let direct_out = tempfile::tempdir().unwrap();
    let home = directories::BaseDirs::new().unwrap();
    let log_paths = vec![Path::new("/state/alix-test.log").to_path_buf()];
    let direct = alix::bug_report::write_bundle_with(&alix::bug_report::BundleOptions {
        root: guard.dir(),
        out_dir: direct_out.path(),
        config_files: &[],
        log_paths: &log_paths,
        include_deck: None,
        home: home.home_dir(),
        tokens: &["secret".to_string()],
        now_ms,
    })
    .unwrap();
    assert_eq!(response.body, std::fs::read(direct.path).unwrap());
}

/// Close arms answer 200 with no job active (a deleted arm would 404).
#[test]
fn share_and_receive_close_arms_exist() {
    let (base, _guard) = spawn_test_server();
    assert_eq!(200, post_json(&base, "/api/share/close", "{}").status);
    assert_eq!(200, post_json(&base, "/api/receive/close", "{}").status);
    assert_eq!(
        200,
        post_json(&base, "/api/remote/generate/close", "{}").status
    );
}

/// The trace tutor: a question lands in the trace transcript, and a note
/// condensed from it is appended to the trace deck file.
#[test]
fn trace_ask_question_then_note_writes_to_the_checkpoint() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let count = scripts.path().join("calls");
    let fake = scripts.path().join("fake-trace-tutor");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\ncat >/dev/null\necho x >> {count}\nif [ \"$(wc -l < {count})\" -gt 1 ]; then echo '- the hop forwards the value'; else echo 'a trace answer'; fi\n",
            count = count.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (base, guard) = spawn_full_server(Some(&fake));
    post_json(&base, "/api/select", r#"{"deck":"trace.md"}"#);

    let resp = post_gated(&base, "/api/trace/ask", r#"{"question":"why?"}"#);
    assert_eq!(200, resp.status);
    let body = poll_until(&base, "/api/trace/ask", |b| b["thinking"] == false);
    assert_eq!(1, body["transcript"].as_array().unwrap().len(), "{body}");

    let resp = post_gated(&base, "/api/trace/ask/note", "{}");
    assert_eq!(200, resp.status);
    poll_until(&base, "/api/trace/ask", |b| b["thinking"] == false);
    let deck = std::fs::read_to_string(guard.dir().join("trace.md")).unwrap();
    assert!(
        !deck.contains("the hop forwards the value"),
        "the authored trace deck must not carry the note: {deck}"
    );
    let sidecar = std::fs::read_to_string(guard.dir().join("trace.local.md"))
        .expect("the trace note went to a sidecar");
    assert!(
        sidecar.contains("the hop forwards the value"),
        "sidecar: {sidecar}"
    );
    assert!(
        sidecar.contains("<!-- note: card-t1"),
        "the note is addressed to the checkpoint's card: {sidecar}"
    );
}

/// Recent history is recorded through the owner and drives the listing
/// order: the most recently selected deck leads the recent section.
#[test]
fn recent_ordering_over_the_wire_follows_selects() {
    let _lock = exec_lock();
    let (base, _guard) = spawn_full_server(None);

    post_json(&base, "/api/select", r#"{"deck":"sample.md"}"#);
    post_gated(&base, "/api/deselect", "{}");
    post_json(&base, "/api/select", r#"{"deck":"choice.md"}"#);
    post_gated(&base, "/api/deselect", "{}");

    let resp = http(&base, "GET", "/api/decks", &[], &[]);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    let recent: Vec<&str> = body["recent"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["name"].as_str().unwrap())
        .collect();
    let sample = recent.iter().position(|n| *n == "sample.md").unwrap();
    let choice = recent.iter().position(|n| *n == "choice.md").unwrap();
    assert!(
        choice < sample,
        "the later select leads the recent ordering: {recent:?}"
    );
}

/// Every gated route, not just one: a stale echo must 409 and the session
/// must not move. Kills the guard-disabling mutants route by route.
#[test]
fn every_gated_route_rejects_a_stale_revision_and_mutates_nothing() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let fake = fake_reply(scripts.path(), "an answer");
    let (base, _guard) = spawn_full_server(Some(&fake));
    let resp = post_json(&base, "/api/select", r#"{"deck":"choice-armed.md"}"#);
    assert_eq!(200, resp.status);

    let gated: &[(&str, &str)] = &[
        ("/api/grade", r#"{"grade":"passed"}"#),
        ("/api/skip", "{}"),
        ("/api/introduce", "{}"),
        ("/api/check", r#"{"lines":["x"]}"#),
        ("/api/choose", r#"{"index":0,"card":"CURRENT"}"#),
        ("/api/remove", "{}"),
        ("/api/restart", "{}"),
        ("/api/ask", r#"{"question":"why?"}"#),
        ("/api/ask/note", "{}"),
        ("/api/ask/card/draft", "{}"),
        ("/api/ask/card/create", r#"{"front":"f","back":["b"]}"#),
    ];
    for (path, body) in gated {
        let state = http(&base, "GET", "/api/state", &[], &[]);
        let before: serde_json::Value = serde_json::from_slice(&state.body).unwrap();
        let fresh = before["study_revision"]
            .as_u64()
            .expect("revision on state");
        let stale = fresh.wrapping_sub(1).to_string();
        // The bodies are fixed but the card id is minted per run: `CURRENT`
        // stands in for it, so the stale revision is the only thing wrong.
        let body = body.replace("CURRENT", before["card"]["id"].as_str().unwrap_or_default());

        let resp = http(
            &base,
            "POST",
            path,
            &[
                ("Content-Type", "application/json"),
                ("X-Alix-Study-Revision", &stale),
            ],
            body.as_bytes(),
        );
        assert_eq!(409, resp.status, "{path} must reject a stale echo");

        let state = http(&base, "GET", "/api/state", &[], &[]);
        let after: serde_json::Value = serde_json::from_slice(&state.body).unwrap();
        assert_eq!(
            fresh,
            after["study_revision"].as_u64().unwrap(),
            "{path} must not advance the revision on a stale echo"
        );
        assert_eq!(
            before["card"]["front"], after["card"]["front"],
            "{path} must not move the session on a stale echo"
        );
    }
}

/// Each accepted card-advancing mutation strictly advances the revision, so
/// the previous echo goes stale. Kills the bump-corruption mutants (a
/// revision pinned at its old value re-accepts the replay forever).
#[test]
fn every_accepted_mutation_advances_the_revision() {
    let (base, _guard) = spawn_test_server();
    select_fixture(&base);

    // `remove` runs last: it deletes the current card from the deck file, so
    // the earlier routes keep the fixture's full queue.
    for (path, body) in [
        ("/api/skip", "{}"),
        ("/api/introduce", "{}"),
        ("/api/restart", "{}"),
        ("/api/grade", r#"{"grade":"passed"}"#),
        ("/api/remove", "{}"),
    ] {
        let state = http(&base, "GET", "/api/state", &[], &[]);
        let before: serde_json::Value = serde_json::from_slice(&state.body).unwrap();
        let fresh = before["study_revision"].as_u64().unwrap();

        let resp = post_gated(&base, path, body);
        assert_eq!(200, resp.status, "{path}");
        let resp_body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
        let bumped = resp_body["study_revision"].as_u64().unwrap();
        assert!(
            bumped > fresh,
            "{path} must strictly advance the revision ({fresh} -> {bumped})"
        );

        // The just-used echo is now stale: the replay is refused.
        let resp = http(
            &base,
            "POST",
            path,
            &[
                ("Content-Type", "application/json"),
                ("X-Alix-Study-Revision", &fresh.to_string()),
            ],
            body.as_bytes(),
        );
        assert_eq!(409, resp.status, "{path} replay with the used echo");
    }
}

/// The transition family: select, deselect, browse, and a trace-deck
/// select each replace or drop the active session, and every one must
/// strictly advance `study_revision`, or an in-flight card-relative request
/// from the old session could land on the new one. Browse and trace payloads
/// carry no revision, so their bumps are measured through the next select's
/// delta: transition plus select is at least two.
#[test]
fn every_session_transition_strictly_advances_the_revision() {
    // The full server: a trace-deck select routes through the trace classifier.
    let (base, _guard) = spawn_full_server(None);
    let rev = |b: &serde_json::Value| b["study_revision"].as_u64().unwrap();

    let state = http(&base, "GET", "/api/state", &[], &[]);
    let r0 = rev(&serde_json::from_slice(&state.body).unwrap());

    let resp = post_json(&base, "/api/select", r#"{"deck":"sample.md"}"#);
    assert_eq!(200, resp.status);
    let r1 = rev(&serde_json::from_slice(&resp.body).unwrap());
    assert!(r1 > r0, "select must advance the revision ({r0} -> {r1})");

    let resp = post_gated(&base, "/api/deselect", "{}");
    assert_eq!(200, resp.status);
    let r2 = rev(&serde_json::from_slice(&resp.body).unwrap());
    assert!(r2 > r1, "deselect must advance the revision ({r1} -> {r2})");

    let resp = post_json(&base, "/api/select", r#"{"deck":"sample.md"}"#);
    assert_eq!(200, resp.status);
    let r3 = rev(&serde_json::from_slice(&resp.body).unwrap());
    let resp = post_json(&base, "/api/browse", r#"{"deck":"sample.md"}"#);
    assert_eq!(200, resp.status);
    let resp = post_json(&base, "/api/select", r#"{"deck":"sample.md"}"#);
    assert_eq!(200, resp.status);
    let r4 = rev(&serde_json::from_slice(&resp.body).unwrap());
    assert!(
        r4 >= r3 + 2,
        "browse and the following select must each advance the revision ({r3} -> {r4})"
    );

    let resp = post_json(&base, "/api/select", r#"{"deck":"trace.md"}"#);
    assert_eq!(200, resp.status);
    let resp = post_json(&base, "/api/select", r#"{"deck":"sample.md"}"#);
    assert_eq!(200, resp.status);
    let r5 = rev(&serde_json::from_slice(&resp.body).unwrap());
    assert!(
        r5 >= r4 + 2,
        "a trace select and the following select must each advance the revision ({r4} -> {r5})"
    );
}

/// The dropped-reply guard: every card-relative mutation echoes the state's
/// `study_revision`; a replay with the revision that was current when the
/// lost reply's request was accepted must 409 and mutate nothing, so a
/// retried grade can never grade the NEXT card.
#[test]
fn a_replayed_grade_with_a_stale_revision_conflicts_and_mutates_nothing() {
    let (base, _guard) = spawn_test_server();
    select_fixture(&base);

    let state = http(&base, "GET", "/api/state", &[], &[]);
    let body: serde_json::Value = serde_json::from_slice(&state.body).unwrap();
    let revision = body["study_revision"].as_u64().expect("revision on state");
    let first_front = body["card"]["front"].clone();

    let resp = http(
        &base,
        "POST",
        "/api/introduce",
        &[
            ("Content-Type", "application/json"),
            ("X-Alix-Study-Revision", &revision.to_string()),
        ],
        b"{}",
    );
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    let advanced_front = body["card"]["front"].clone();
    assert_ne!(first_front, advanced_front, "the session advanced: {body}");

    // The replay carries the OLD revision (its reply was "lost").
    let resp = http(
        &base,
        "POST",
        "/api/introduce",
        &[
            ("Content-Type", "application/json"),
            ("X-Alix-Study-Revision", &revision.to_string()),
        ],
        b"{}",
    );
    assert_eq!(409, resp.status, "a stale replay must conflict");
    let state = http(&base, "GET", "/api/state", &[], &[]);
    let body: serde_json::Value = serde_json::from_slice(&state.body).unwrap();
    assert_eq!(
        advanced_front, body["card"]["front"],
        "the stale replay must not have advanced the session: {body}"
    );
}

/// Clients that do not speak the revision contract are refused loudly, not
/// silently accepted with no protection.
#[test]
fn an_oversized_json_body_is_refused_instead_of_being_buffered() {
    let (base, _guard) = spawn_test_server();
    select_fixture(&base);

    // Just past the 256 KiB cap. The point is not the exact number: an
    // uncapped reader keeps consuming while a client keeps sending, so the
    // limit is what stops one request from growing the server's memory. That
    // ordinary bodies still parse is covered by every other test in this file.
    // A REAL deck plus padding in an ignored field: parsed, this body is
    // valid and the route answers on the deck's own merits. Only its size can
    // make it a 413, so the assertion cannot pass for the wrong reason.
    let padded = format!(
        "{{\"deck\":\"sample.md\",\"pad\":\"{}\"}}",
        "x".repeat(256 * 1024 + 1)
    );
    let oversized = post_json(&base, "/api/exam/start", &padded);

    let small = format!("{{\"deck\":\"sample.md\",\"pad\":\"{}\"}}", "x".repeat(16));
    let ordinary = post_json(&base, "/api/exam/start", &small);

    assert_ne!(
        oversized.status, ordinary.status,
        "the same body must be treated differently once it is oversized \
         (both answered {})",
        ordinary.status
    );
    assert_eq!(
        413, oversized.status,
        "an oversized body must be refused, not read to the end"
    );
}

/// Sends the head and `sent`, declares `declared` bytes, and returns the
/// status without ever sending the rest. `None` means the server was still
/// waiting for more body when the timeout passed.
fn post_stalled(
    base: &str,
    path: &str,
    headers: &[(&str, &str)],
    declared: usize,
    sent: &[u8],
) -> Option<u16> {
    let host = base.strip_prefix("http://").unwrap();
    let mut stream = TcpStream::connect(host).unwrap();
    let mut head = format!("POST {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    push_default_authorization(&mut head, headers);
    head.push_str(&format!("Content-Length: {declared}\r\n\r\n"));
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(sent).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut raw = Vec::new();
    let mut chunk = [0u8; 1024];
    while !raw.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return None,
            Ok(read) => raw.extend_from_slice(&chunk[..read]),
        }
    }
    String::from_utf8_lossy(&raw)
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
}

#[derive(Clone, Copy)]
enum BodyLimit {
    Capped,
    /// The handler takes no body.
    None,
}

const POST_ROUTE_BODY_LIMITS: &[(&str, BodyLimit)] = &[
    ("/api/sync/push", BodyLimit::Capped),
    ("/api/select", BodyLimit::Capped),
    ("/api/browse", BodyLimit::Capped),
    ("/api/deck-drawer", BodyLimit::Capped),
    ("/api/reset", BodyLimit::Capped),
    ("/api/library/remove/preview", BodyLimit::Capped),
    ("/api/library/remove", BodyLimit::Capped),
    ("/api/workspace/deadline", BodyLimit::Capped),
    ("/api/import", BodyLimit::Capped),
    ("/api/generate", BodyLimit::Capped),
    ("/api/generate/close", BodyLimit::None),
    ("/api/share", BodyLimit::Capped),
    ("/api/share/close", BodyLimit::None),
    ("/api/receive", BodyLimit::Capped),
    ("/api/receive/close", BodyLimit::None),
    ("/api/receive/zip", BodyLimit::Capped),
    ("/api/deselect", BodyLimit::None),
    ("/api/grade", BodyLimit::Capped),
    ("/api/skip", BodyLimit::None),
    ("/api/introduce", BodyLimit::None),
    ("/api/check", BodyLimit::Capped),
    ("/api/choose", BodyLimit::Capped),
    ("/api/hint", BodyLimit::Capped),
    ("/api/confidence", BodyLimit::Capped),
    ("/api/remove", BodyLimit::None),
    ("/api/restart", BodyLimit::None),
    ("/api/ask", BodyLimit::Capped),
    ("/api/ask/note", BodyLimit::None),
    ("/api/ask/card/draft", BodyLimit::None),
    ("/api/ask/card/create", BodyLimit::Capped),
    ("/api/exam/start", BodyLimit::Capped),
    ("/api/exam/generate", BodyLimit::Capped),
    ("/api/exam/generate/cancel", BodyLimit::Capped),
    ("/api/exam/answer", BodyLimit::Capped),
    ("/api/exam/grade", BodyLimit::Capped),
    ("/api/exam/remediate", BodyLimit::None),
    ("/api/exam/close", BodyLimit::None),
    ("/api/augment/open", BodyLimit::Capped),
    ("/api/augment/generate", BodyLimit::Capped),
    ("/api/augment/remove", BodyLimit::Capped),
    ("/api/augment/close", BodyLimit::None),
    ("/api/trace/predict", BodyLimit::Capped),
    ("/api/trace/grade", BodyLimit::Capped),
    ("/api/trace/restart", BodyLimit::None),
    ("/api/trace/ask", BodyLimit::Capped),
    ("/api/trace/ask/note", BodyLimit::None),
    ("/api/trace/leave", BodyLimit::None),
    ("/api/walk", BodyLimit::Capped),
    ("/api/tutorial", BodyLimit::None),
    ("/api/walk/choose", BodyLimit::Capped),
    ("/api/walk/reveal", BodyLimit::None),
    ("/api/walk/grade", BodyLimit::Capped),
    ("/api/walk/hint", BodyLimit::Capped),
    ("/api/walk/restart", BodyLimit::None),
    ("/api/walk/leave", BodyLimit::None),
    ("/api/walk/ask", BodyLimit::Capped),
    ("/api/walk/ask/note", BodyLimit::None),
    ("/api/walk/ask/card/draft", BodyLimit::None),
    ("/api/walk/ask/card/create", BodyLimit::Capped),
    ("/api/remote/ask", BodyLimit::Capped),
    ("/api/remote/ask/draft", BodyLimit::Capped),
    ("/api/remote/ask/note", BodyLimit::Capped),
    ("/api/remote/ask/card", BodyLimit::Capped),
    ("/api/remote/exam/start", BodyLimit::Capped),
    ("/api/remote/exam/close", BodyLimit::Capped),
    ("/api/remote/exam/grading", BodyLimit::Capped),
    ("/api/remote/exam/grading/remediate", BodyLimit::Capped),
    ("/api/remote/exam/grading/close", BodyLimit::Capped),
    ("/api/remote/generate", BodyLimit::Capped),
    ("/api/remote/generate/close", BodyLimit::None),
];

/// A share request that gets through must not start the real transfer tool.
fn without_a_transfer_tool<R>(path: &str, send: impl FnOnce() -> R) -> R {
    if path == "/api/share" {
        let no_tools = TempDir::new().unwrap();
        with_empty_path(no_tools.path(), send)
    } else {
        send()
    }
}

fn post_with_declared_length(
    base: &str,
    path: &str,
    headers: &[(&str, &str)],
    declared: usize,
    sent: &[u8],
) -> Option<u16> {
    let host = base.strip_prefix("http://").unwrap();
    let mut stream = TcpStream::connect(host).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut head = format!("POST {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    push_default_authorization(&mut head, headers);
    head.push_str(&format!("Content-Length: {declared}\r\n\r\n"));
    stream.write_all(head.as_bytes()).ok()?;
    stream.write_all(sent).ok()?;
    if sent.len() < declared {
        stream.shutdown(std::net::Shutdown::Write).ok()?;
    }
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw);
    String::from_utf8_lossy(&raw)
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
}

fn post_routes_in_the_route_table() -> Vec<String> {
    serve::ROUTES
        .iter()
        .filter(|route| route.method == RouteMethod::Post)
        .map(|route| route.path.to_string())
        .collect()
}

fn route_body_cap(path: &str) -> Option<BodyCap> {
    serve::ROUTES
        .iter()
        .find(|route| route.method == RouteMethod::Post && route.path == path)
        .map(|route| route.body)
}

#[test]
fn law_every_request_body_read_in_the_server_goes_through_the_capped_reader() {
    let mut sites = 0;
    let mut files = Vec::new();
    let mut pending = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src/serve")];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.push(path);
            }
        }
    }
    let mut handoffs = 0;
    let mut offenders = Vec::new();
    for path in files {
        let file = path.file_name().unwrap().to_string_lossy().into_owned();
        let source = std::fs::read_to_string(&path).unwrap();
        for (number, line) in source.lines().enumerate() {
            let site = format!("{}:{}: {}", path.display(), number + 1, line.trim());
            if line.contains("to_bytes(") && !line.contains("into_bytes(") {
                offenders.push(format!("collects a body outside collect_capped: {site}"));
            }
            if line.contains("fn collect_capped(") {
                if file == "body.rs" {
                    sites += 1;
                } else {
                    offenders.push(format!("a second body collector: {site}"));
                }
            }
            if line.contains("into_body(") {
                if file == "router.rs" {
                    handoffs += 1;
                } else {
                    offenders.push(format!("takes a request body outside the router: {site}"));
                }
            }
            for extractor in ["Json<", "Form<", "RawForm", "Multipart", "BodyStream"] {
                if line.contains(extractor) {
                    offenders.push(format!("names the body extractor {extractor}: {site}"));
                }
            }
        }
    }
    assert!(offenders.is_empty(), "{offenders:#?}");
    assert_eq!(1, sites, "collect_capped is the one body collector");
    assert_eq!(
        1, handoffs,
        "the router hands each body to the capped reader once"
    );
}

#[test]
fn law_every_post_route_answers_a_body_past_its_cap_without_reading_on() {
    let (base, _guard) = spawn_test_server();
    let root_id = sync_root_id(&base);

    let in_source = post_routes_in_the_route_table();
    let tabled: Vec<&str> = POST_ROUTE_BODY_LIMITS.iter().map(|(p, _)| *p).collect();
    let untabled: Vec<&String> = in_source
        .iter()
        .filter(|p| !tabled.contains(&p.as_str()))
        .collect();
    let stale: Vec<&&str> = tabled
        .iter()
        .filter(|p| !in_source.iter().any(|s| s == **p))
        .collect();
    assert!(
        untabled.is_empty() && stale.is_empty(),
        "the body-limit table must name exactly the POST routes of ROUTES: \
         untabled {untabled:?}, stale {stale:?}"
    );

    let headers = [
        ("Content-Type", "application/json"),
        ("X-Alix-Study-Revision", "0"),
        ("X-Alix-Root", root_id.as_str()),
        ("X-Alix-Pulled-Revision", "none"),
    ];
    let mut failures = Vec::new();
    for (path, limit) in POST_ROUTE_BODY_LIMITS {
        let cap = match (*limit, route_body_cap(path)) {
            (BodyLimit::Capped, Some(BodyCap::Capped(cap))) => cap,
            (BodyLimit::None, Some(BodyCap::Unread)) => {
                let declared = 256 * 1024 + 1;
                let got = without_a_transfer_tool(path, || {
                    post_stalled(&base, path, &headers, declared, &[b' '; 16])
                });
                if got.is_none() {
                    failures.push(format!(
                        "{path}: takes no body, but no answer to a stalled {declared}-byte body"
                    ));
                }
                continue;
            }
            (_, cap) => {
                failures.push(format!(
                    "{path}: the table and ROUTES disagree on whether it reads a body ({cap:?})"
                ));
                continue;
            }
        };
        let mut at_cap = br#"{"deck":"sample.md","pad":""#.to_vec();
        at_cap.resize(cap, b'x');

        let one_past = without_a_transfer_tool(path, || {
            post_stalled(&base, path, &headers, cap + 1, &at_cap[..16])
        });
        if one_past != Some(413) {
            failures.push(format!(
                "{path}: one byte past the cap of {cap}: wanted 413 without reading on, got {one_past:?}"
            ));
        }

        let collected = without_a_transfer_tool(path, || {
            post_with_declared_length(&base, path, &headers, cap, &at_cap)
        });
        if matches!(collected, None | Some(413)) {
            failures.push(format!(
                "{path}: a body of exactly the cap of {cap} got {collected:?}"
            ));
        }

        let cut_short = without_a_transfer_tool(path, || {
            post_with_declared_length(&base, path, &headers, 64, &at_cap[..32])
        });
        if cut_short != Some(400) {
            failures.push(format!(
                "{path}: a body that ends at 32 of 64 declared bytes: wanted 400, got {cut_short:?}"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} route(s) broke the body-cap law:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn a_card_relative_mutation_without_the_revision_header_is_a_400() {
    let (base, _guard) = spawn_test_server();
    select_fixture(&base);

    let resp = post_json(&base, "/api/introduce", "{}");
    assert_eq!(400, resp.status);
}

/// ADR 0027: advancing the card makes an older tutor completion ineligible.
/// The fake backend parks on a FIFO; the card advances while it thinks; the
/// released answer must be dropped, never shown under the new card.
#[test]
fn a_tutor_answer_arriving_after_a_card_advance_is_dropped() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let started = scripts.path().join("started");
    let fifo = scripts.path().join("release.fifo");
    mkfifo_at(&fifo);
    let fake = scripts.path().join("parked-tutor");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\ncat >/dev/null\n: > {started}\nread _ < {fifo}\necho \"a late answer\"\n",
            started = started.display(),
            fifo = fifo.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (base, _guard) = spawn_full_server(Some(&fake));
    select_fixture(&base);

    let resp = post_gated(&base, "/api/ask", r#"{"question":"why?"}"#);
    assert_eq!(200, resp.status);
    let probe_started = Instant::now();
    while !started.exists() {
        assert!(
            probe_started.elapsed() < HANG_BUDGET,
            "the tutor never spawned the fake backend"
        );
        thread::sleep(Duration::from_millis(5));
    }

    let resp = post_gated(&base, "/api/skip", "{}");
    assert_eq!(200, resp.status);
    release_fifo(&fifo);

    let body = poll_until(&base, "/api/ask", |b| b["thinking"] == false);
    assert_eq!(
        0,
        body["transcript"].as_array().unwrap().len(),
        "the late answer must not enter the new card's transcript: {body}"
    );
}

#[test]
fn server_shutdown_cancels_the_in_flight_tutor_worker() {
    fn process_exists(pid: u32) -> bool {
        std::process::Command::new("/bin/kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
    }

    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let started = scripts.path().join("started");
    let pid_file = scripts.path().join("pid");
    let fifo = scripts.path().join("release.fifo");
    mkfifo_at(&fifo);
    let fake = scripts.path().join("parked-tutor");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\ncat >/dev/null\necho $$ > {pid_file}\n: > {started}\nread _ < {fifo}\necho done\n",
            pid_file = pid_file.display(),
            started = started.display(),
            fifo = fifo.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (base, guard) = spawn_full_server(Some(&fake));
    select_fixture(&base);
    assert_eq!(
        200,
        post_gated(&base, "/api/ask", r#"{"question":"why?"}"#).status
    );

    let deadline = Instant::now() + HANG_BUDGET;
    while !started.exists() {
        assert!(Instant::now() < deadline, "the tutor worker never started");
        thread::yield_now();
    }
    let pid: u32 = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(
        process_exists(pid),
        "the parked tutor must still be running"
    );

    drop(guard);
    let survived_shutdown = process_exists(pid);

    if survived_shutdown {
        release_fifo(&fifo);
        let deadline = Instant::now() + HANG_BUDGET;
        while process_exists(pid) && Instant::now() < deadline {
            thread::yield_now();
        }
    }
    assert!(
        !survived_shutdown,
        "shutdown returned while tutor subprocess {pid} was still alive"
    );
}

#[test]
fn server_shutdown_cancels_tutor_descendant_processes() {
    fn process_exists(pid: u32) -> bool {
        std::process::Command::new("/bin/kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
    }

    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let started = scripts.path().join("started");
    let pid_file = scripts.path().join("descendant-pid");
    let fifo = scripts.path().join("release.fifo");
    mkfifo_at(&fifo);
    let descendant = scripts.path().join("descendant");
    std::fs::write(
        &descendant,
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\necho $$ > {pid_file}\n: > {started}\nread _ < {fifo}\n",
            pid_file = pid_file.display(),
            started = started.display(),
            fifo = fifo.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&descendant, std::fs::Permissions::from_mode(0o755)).unwrap();
    let fake = scripts.path().join("tutor-with-descendant");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\ncat >/dev/null\n{descendant} &\nwait\n",
            descendant = descendant.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (base, guard) = spawn_full_server(Some(&fake));
    select_fixture(&base);
    assert_eq!(
        200,
        post_gated(&base, "/api/ask", r#"{"question":"why?"}"#).status
    );

    let deadline = Instant::now() + HANG_BUDGET;
    while !started.exists() {
        assert!(
            Instant::now() < deadline,
            "the tutor descendant never started"
        );
        thread::yield_now();
    }
    let pid: u32 = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(
        process_exists(pid),
        "the parked descendant must still be running"
    );

    drop(guard);
    let deadline = Instant::now() + HANG_BUDGET;
    while process_exists(pid) && Instant::now() < deadline {
        thread::yield_now();
    }
    let survived_shutdown = process_exists(pid);

    if survived_shutdown {
        release_fifo(&fifo);
        let deadline = Instant::now() + HANG_BUDGET;
        while process_exists(pid) && Instant::now() < deadline {
            thread::yield_now();
        }
    }
    assert!(
        !survived_shutdown,
        "tutor descendant {pid} was still alive after the {HANG_BUDGET:?} shutdown budget"
    );
}

#[test]
fn server_shutdown_cancels_the_in_flight_remote_tutor_worker() {
    fn process_exists(pid: u32) -> bool {
        std::process::Command::new("/bin/kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
    }

    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let started = scripts.path().join("started");
    let pid_file = scripts.path().join("pid");
    let fifo = scripts.path().join("release.fifo");
    mkfifo_at(&fifo);
    let fake = scripts.path().join("parked-remote-tutor");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\ncat >/dev/null\necho $$ > {pid_file}\n: > {started}\nread _ < {fifo}\necho done\n",
            pid_file = pid_file.display(),
            started = started.display(),
            fifo = fifo.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (base, guard) = spawn_full_server(Some(&fake));
    let response = post_json(
        &base,
        "/api/remote/ask",
        r#"{"card":{"deck_id":"deck-d1","card_id":"card-q1","subject":"sample.md","front":"2 + 2","back":["4"],"at":null},
            "history":[],"question":"why?"}"#,
    );
    assert_eq!(200, response.status);

    let deadline = Instant::now() + HANG_BUDGET;
    while !started.exists() {
        assert!(
            Instant::now() < deadline,
            "the remote tutor worker never started"
        );
        thread::yield_now();
    }
    let pid: u32 = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(
        process_exists(pid),
        "the parked remote tutor must still be running"
    );

    drop(guard);
    let survived_shutdown = process_exists(pid);

    if survived_shutdown {
        release_fifo(&fifo);
        let deadline = Instant::now() + HANG_BUDGET;
        while process_exists(pid) && Instant::now() < deadline {
            thread::yield_now();
        }
    }
    assert!(
        !survived_shutdown,
        "shutdown returned while remote tutor subprocess {pid} was still alive"
    );
}

/// ADR 0056: a condense completing after the card advanced lands on the card
/// it was asked on, never on the new card. While it settles the slot is held
/// and reports the previous card; the new card's transcript stays empty.
#[test]
fn a_tutor_note_arriving_after_a_card_advance_lands_on_the_card_it_was_asked_on() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let started = scripts.path().join("started");
    let fifo = scripts.path().join("release.fifo");
    mkfifo_at(&fifo);
    // First call answers immediately (builds the transcript); the second
    // (the condense) parks on the FIFO.
    let count = scripts.path().join("calls");
    let fake = scripts.path().join("parked-note");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\ncat >/dev/null\necho x >> {count}\nif [ \"$(wc -l < {count})\" -gt 1 ]; then : > {started}; read _ < {fifo}; echo 'NOTE: a very late note'; else echo 'an answer'; fi\n",
            count = count.display(),
            started = started.display(),
            fifo = fifo.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (base, guard) = spawn_full_server(Some(&fake));
    select_fixture(&base);
    let sidecar = alix::personal::sidecar_path(&guard.dir().join("sample.md"));

    post_gated(&base, "/api/ask", r#"{"question":"why?"}"#);
    poll_until(&base, "/api/ask", |b| b["thinking"] == false);
    let resp = post_gated(&base, "/api/ask/note", "{}");
    assert_eq!(200, resp.status);
    let probe_started = Instant::now();
    while !started.exists() {
        assert!(
            probe_started.elapsed() < HANG_BUDGET,
            "the condense never reached the fake backend"
        );
        thread::sleep(Duration::from_millis(5));
    }
    let left = get_json(&base, "/api/state")["card"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    post_gated(&base, "/api/skip", "{}");
    let next = get_json(&base, "/api/state")["card"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(left, next, "the skip must advance to another card");
    let held = get_json(&base, "/api/ask");
    assert_eq!(true, held["thinking"], "the slot stays held: {held}");
    assert_eq!(
        true, held["previous_card"],
        "the held slot names the previous card: {held}"
    );
    assert_eq!(
        0,
        held["transcript"].as_array().unwrap().len(),
        "the new card starts with an empty transcript: {held}"
    );
    assert_eq!(false, held["can_distill"], "nothing to distill yet: {held}");
    assert!(
        !sidecar.exists(),
        "nothing is written before the condense settles"
    );

    release_fifo(&fifo);
    let settled = poll_until(&base, "/api/ask", |b| b["thinking"] == false);
    assert_eq!("note saved", settled["status"], "settled: {settled}");
    assert_eq!(false, settled["previous_card"], "settled: {settled}");
    assert_eq!(
        0,
        settled["transcript"].as_array().unwrap().len(),
        "the settled note leaves the new card's transcript alone: {settled}"
    );
    let text = std::fs::read_to_string(&sidecar)
        .unwrap_or_else(|e| panic!("{} unreadable: {e}", sidecar.display()));
    assert!(
        text.contains(&format!(
            "<!-- note: {left} -->\n> [!NOTE]\n> NOTE: a very late note\n"
        )),
        "the note is addressed to the card it was asked on:\n{text}"
    );
    assert!(
        !text.contains(&format!("note: {next}")),
        "the new card gets nothing:\n{text}"
    );
    let deck = std::fs::read_to_string(guard.dir().join("sample.md")).unwrap();
    assert!(
        !deck.contains("a very late note"),
        "the authored deck is never written: {deck}"
    );
}

/// The draft keeps ADR 0027's rule: a card drafted after the card advanced
/// belongs to a transcript that is gone, so it is dropped, never offered under
/// the new card.
#[test]
fn a_tutor_draft_arriving_after_a_card_advance_is_dropped() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let started = scripts.path().join("started");
    let fifo = scripts.path().join("release.fifo");
    mkfifo_at(&fifo);
    let count = scripts.path().join("calls");
    let fake = scripts.path().join("parked-draft");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\ncat >/dev/null\necho x >> {count}\nif [ \"$(wc -l < {count})\" -gt 1 ]; then : > {started}; read _ < {fifo}; printf '## a late front\\na late back\\n'; else echo 'an answer'; fi\n",
            count = count.display(),
            started = started.display(),
            fifo = fifo.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (base, guard) = spawn_full_server(Some(&fake));
    select_fixture(&base);

    post_gated(&base, "/api/ask", r#"{"question":"why?"}"#);
    poll_until(&base, "/api/ask", |b| b["thinking"] == false);
    assert_eq!(200, post_gated(&base, "/api/ask/card/draft", "{}").status);
    let probe_started = Instant::now();
    while !started.exists() {
        assert!(
            probe_started.elapsed() < HANG_BUDGET,
            "the draft never reached the fake backend"
        );
        thread::sleep(Duration::from_millis(5));
    }

    post_gated(&base, "/api/skip", "{}");
    let dropped = get_json(&base, "/api/ask");
    assert_eq!(
        false, dropped["thinking"],
        "a late draft is dropped at once: {dropped}"
    );
    release_fifo(&fifo);
    let body = poll_until(&base, "/api/ask", |b| b["thinking"] == false);
    assert_eq!(
        serde_json::Value::Null,
        body["draft"],
        "no draft under the new card: {body}"
    );
    assert!(
        !alix::personal::sidecar_path(&guard.dir().join("sample.md")).exists(),
        "a dropped draft writes nothing"
    );
}

/// A passed exam's mastery write rides the owner's save accounting: a
/// transient save failure surfaces as `save_error`, and the mastery is
/// retried by the next transition flush instead of being dropped silently
/// with the store replacement.
#[test]
fn a_mastery_save_failure_surfaces_and_the_mastery_survives_repair() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let grades_path = scripts.path().join("grades");
    std::fs::write(
        &grades_path,
        r#"{"grades":[{"verdict":"pass","feedback":"good","missed":[]}]}"#,
    )
    .unwrap();
    let fake = branching_exam_cli(scripts.path(), &grades_path);
    let (base, guard) = spawn_full_server_fixture(Some(&fake), write_exam_deck_fixture, |_| {});
    prepare_exam(&base, r#"{"deck":"examws/examdeck.md"}"#);
    post_json(&base, "/api/exam/start", r#"{"deck":"examws/examdeck.md"}"#);
    poll_until(&base, "/api/exam", |b| b["phase"] == "answering");
    let state_dir = private_state_root(&guard.dir().join(EXAM_WS));
    break_state_dir(&state_dir);

    post_json(&base, "/api/exam/grade", r#"{"text":"a1"}"#);
    let body = poll_until(&base, "/api/exam", |b| b["phase"] != "grading");
    assert_eq!(true, body["topics"][0]["pass"], "body: {body}");

    let resp = http(&base, "GET", "/api/state", &[], &[]);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert!(
        body["save_error"].as_str().is_some(),
        "the failed mastery save must surface: {body}"
    );

    repair_state_dir(&state_dir);
    let resp = post_json(&base, "/api/exam/close", "{}");
    assert_eq!(200, resp.status);

    assert_eq!(
        Some(true),
        deck_row_flag(&base, "examws/examdeck.md", "mastered"),
        "the mastery must survive the repaired flush"
    );
}

// ── Trace (a two-hop trace deck) ───────────────────────────────────────────

/// `/api/select` classifies through the real `assemble::select`; this pins that
/// the trace fixture round-trips as a trace through that real classifier, not
/// a harness replica.
#[test]
fn selecting_a_trace_deck_returns_a_trace_through_the_real_classifier() {
    let (base, _guard) = spawn_full_server(None);

    let resp = post_json(&base, "/api/select", r#"{"deck":"trace.md"}"#);

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("trace", body["kind"], "body: {body}");
}

#[test]
fn selecting_a_trace_deck_returns_a_trace_dto_not_a_review_state() {
    let (base, _guard) = spawn_full_server(None);

    let resp = post_json(&base, "/api/select", r#"{"deck":"trace.md"}"#);

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("trace", body["kind"], "body: {body}");
    assert_eq!("predict", body["phase"], "body: {body}");
    assert_eq!(1, body["current"], "body: {body}");
    assert_eq!(2, body["total"], "body: {body}");
    assert_eq!("Predict the first hop", body["prompt"], "body: {body}");
}

#[test]
fn trace_predict_then_self_grade_reveals_the_excerpt_and_advances_the_hop() {
    let (base, _guard) = spawn_full_server(None);
    post_json(&base, "/api/select", r#"{"deck":"trace.md"}"#);

    let resp = post_json(&base, "/api/trace/predict", r#"{"text":"my guess"}"#);

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("reveal", body["phase"], "body: {body}");
    assert_eq!("my guess", body["prediction"], "body: {body}");
    assert_eq!("first", body["excerpt"]["lines"][0]["text"], "body: {body}");

    let resp = post_json(&base, "/api/trace/grade", r#"{"delta":"n"}"#);

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("predict", body["phase"], "body: {body}");
    assert_eq!(2, body["current"], "body: {body}");
    assert_eq!("passed", body["path"][0]["delta"], "body: {body}");
}

#[test]
fn trace_restart_resets_to_the_first_hop() {
    let (base, _guard) = spawn_full_server(None);
    post_json(&base, "/api/select", r#"{"deck":"trace.md"}"#);
    post_json(&base, "/api/trace/predict", r#"{"text":"my guess"}"#);
    post_json(&base, "/api/trace/grade", r#"{"delta":"n"}"#); // now on hop 2

    let resp = post_json(&base, "/api/trace/restart", "{}");

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("predict", body["phase"], "body: {body}");
    assert_eq!(1, body["current"], "body: {body}");
}

#[test]
fn trace_restart_preserves_the_configured_scheduler() {
    let (base, guard) =
        spawn_full_server_fixture(None, |_dir| {}, |opts| opts.cfg.review.short_term = false);
    post_json(&base, "/api/select", r#"{"deck":"trace.md"}"#);
    post_json(&base, "/api/trace/predict", r#"{"text":"my guess"}"#);
    post_json(&base, "/api/trace/restart", "{}");
    post_json(&base, "/api/trace/predict", r#"{"text":"my second guess"}"#);
    post_json(&base, "/api/trace/grade", r#"{"delta":"n"}"#);

    let store = open_deck_store(guard.dir(), "trace.md");
    let state = store
        .get("card-t1")
        .and_then(|card| card.recall)
        .expect("the restarted trace grade wrote a Recall schedule");
    assert!(
        state.graduated(),
        "short_term=false still graduates the first pass after restart: state={}, goods={}",
        state.state,
        state.learning_goods,
    );
}

#[test]
fn trace_leave_returns_to_the_picker_state_dto() {
    let (base, _guard) = spawn_full_server(None);
    post_json(&base, "/api/select", r#"{"deck":"trace.md"}"#);

    let resp = post_json(&base, "/api/trace/leave", "{}");

    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("review", body["kind"], "body: {body}");
    assert_eq!("select", body["phase"], "body: {body}");
}

#[test]
fn get_api_trace_with_no_active_trace_yields_409() {
    let (base, _guard) = spawn_full_server(None);

    let resp = http(&base, "GET", "/api/trace", &[], &[]);

    assert_eq!(409, resp.status);
}

// ── Walk (one pass over a deck, no drill) ────────────────────────────────

const WALK_DECK: &str = "---\nformat-version: 1\nid: \"deck-walk\"\n---\n\
# Capitals\n\nEvery country has one.\n\n\
## capital of France\n- [x] Paris\n- [ ] Rome\n- [ ] Berlin\n<!-- choices: single -->\n<!-- id: card-w1 -->\n\n\
## 2 + 2\n> [!TIP]\n> Count on your fingers.\n\n---\n4\n<!-- id: card-w2 -->\n";

fn write_walk_deck(dir: &Path) {
    std::fs::write(dir.join("walk.md"), WALK_DECK).unwrap();
}

fn json_of(resp: &HttpResp) -> serde_json::Value {
    serde_json::from_slice(&resp.body).unwrap_or_default()
}

fn walked_ms(dir: &Path, card: &str) -> Option<u64> {
    open_deck_store(dir, "walk.md")
        .get(card)
        .and_then(|state| state.walked_ms)
}

fn walk_revision(base: &str) -> String {
    let walk = json_of(&http(base, "GET", "/api/walk", &[], &[]));
    walk["study_revision"].as_u64().unwrap_or(0).to_string()
}

/// Posts a walk mutation with the walk's current `study_revision` echoed,
/// the way the web client does.
fn post_walk(base: &str, path: &str, json: &str) -> HttpResp {
    let revision = walk_revision(base);
    http(
        base,
        "POST",
        path,
        &[
            ("Content-Type", "application/json"),
            ("X-Alix-Study-Revision", &revision),
        ],
        json.as_bytes(),
    )
}

fn correct_index(dto: &serde_json::Value) -> usize {
    dto["choices"]
        .as_array()
        .and_then(|choices| choices.iter().position(|choice| choice == "Paris"))
        .unwrap_or_else(|| panic!("the pick offers Paris: {dto}"))
}

#[test]
fn a_cram_walk_opens_after_the_last_walked_item_and_serves_every_item() {
    let (base, guard) = spawn_full_server_fixture(None, write_walk_deck, |_| {});
    let dto = json_of(&post_json(&base, "/api/walk", r#"{"deck":"walk.md"}"#));
    let index = correct_index(&dto);
    post_walk(
        &base,
        "/api/walk/choose",
        &format!(r#"{{"index":{index}}}"#),
    );
    post_walk(&base, "/api/walk/grade", r#"{"grade":"passed"}"#);
    assert!(
        walked_ms(guard.dir(), "card-w1").is_some(),
        "setup: card-w1 is walked and got"
    );

    let opened = |body: &str| {
        let dto = json_of(&post_json(&base, "/api/walk", body));
        (
            dto["card"]["id"].as_str().unwrap_or_default().to_string(),
            dto["total"].as_u64().unwrap_or(9),
        )
    };
    assert_eq!(
        ("card-w2".to_string(), 2),
        opened(r#"{"deck":"walk.md","cram":true}"#),
        "cram: starts after card-w1 and serves both items"
    );
    assert_eq!(
        ("card-w2".to_string(), 1),
        opened(r#"{"deck":"walk.md"}"#),
        "no cram: serves only the item still waiting"
    );
}

#[test]
fn a_walk_picks_flips_saves_each_step_restarts_where_it_stopped_and_yields_to_other_sessions() {
    let (base, guard) = spawn_full_server_fixture(
        None,
        |dir| {
            write_walk_deck(dir);
            write_animals_workspace(dir);
        },
        |_| {},
    );

    // open
    let resp = post_json(&base, "/api/walk", r#"{"deck":"walk.md"}"#);
    let dto = json_of(&resp);
    assert_eq!(
        (200, "walk", "front", "card-w1", "choice", true, 0, 2),
        (
            resp.status,
            dto["kind"].as_str().unwrap_or_default(),
            dto["phase"].as_str().unwrap_or_default(),
            dto["card"]["id"].as_str().unwrap_or_default(),
            dto["mode"].as_str().unwrap_or_default(),
            dto["topic_first"] == true,
            dto["position"].as_u64().unwrap_or(9),
            dto["total"].as_u64().unwrap_or(9),
        ),
        "open: the pick leads and opens its topic: {dto}"
    );
    assert_eq!(
        3,
        dto["choices"].as_array().map_or(0, Vec::len),
        "open: the authored options are offered: {dto}"
    );
    assert_eq!(
        dto["study_revision"].as_u64().unwrap_or(0).to_string(),
        walk_revision(&base),
        "open: the opening walk state carries the revision a pick must echo: {dto}"
    );

    // a pick item opens only through a pick, and a grade on the front is refused
    let revealed = json_of(&post_walk(&base, "/api/walk/reveal", "{}"));
    let graded = post_walk(&base, "/api/walk/grade", r#"{"grade":"passed"}"#).status;
    assert_eq!(
        (("front", 0), 400, None),
        (
            (
                revealed["phase"].as_str().unwrap_or_default(),
                revealed["position"].as_u64().unwrap_or(9)
            ),
            graded,
            walked_ms(guard.dir(), "card-w1"),
        ),
        "pick item: reveal changes nothing and a grade on the front is 400: {revealed}"
    );

    // choose
    let index = correct_index(&dto);
    let resp = post_walk(
        &base,
        "/api/walk/choose",
        &format!(r#"{{"index":{index}}}"#),
    );
    let feedback = json_of(&resp);
    assert_eq!(
        (200, true, index as u64),
        (
            resp.status,
            feedback["passed"] == true,
            feedback["correct"].as_u64().unwrap_or(9)
        ),
        "choose: the correct pick passes: {feedback}"
    );
    let polled = json_of(&http(&base, "GET", "/api/walk", &[], &[]));
    let again = post_walk(&base, "/api/walk/choose", r#"{"index":0}"#).status;
    let shapeless = post_walk(&base, "/api/walk/choose", r#"{"index":0,"indices":[0]}"#).status;
    assert_eq!(
        ("answer", Some("correct"), 400, 400),
        (
            polled["phase"].as_str().unwrap_or_default(),
            polled["pick"].as_str(),
            again,
            shapeless
        ),
        "choose: the answer opens with the pick result, a second pick and a two-shape body are 400: {polled}"
    );
    let partly = post_walk(&base, "/api/walk/grade", r#"{"grade":"partly"}"#).status;
    assert_eq!(
        (400, None),
        (partly, walked_ms(guard.dir(), "card-w1")),
        "grade: Partly after a correct pick is refused and writes nothing"
    );

    // a grade writes walked_ms and the walk grade, and saves
    let dto = json_of(&post_walk(
        &base,
        "/api/walk/grade",
        r#"{"grade":"passed"}"#,
    ));
    let w1 = open_deck_store(guard.dir(), "walk.md")
        .get("card-w1")
        .cloned();
    assert_eq!(
        ("front", "card-w2", "flip", false, 1),
        (
            dto["phase"].as_str().unwrap_or_default(),
            dto["card"]["id"].as_str().unwrap_or_default(),
            dto["mode"].as_str().unwrap_or_default(),
            dto["topic_first"] == true,
            dto["position"].as_u64().unwrap_or(9),
        ),
        "grade: the flip follows within the same topic: {dto}"
    );
    assert!(
        w1.as_ref().is_some_and(|state| state.walked_ms.is_some()
            && state.walk_grade == Some(alix::scheduler::Grade::Pass)
            && state.introduced_ms.is_none()
            && state.recall.is_none()
            && state.recognize.is_none()),
        "grade: card-w1 is on disk with walked_ms, its walk grade and nothing else: {w1:?}"
    );

    // restart mid-walk continues where it stopped
    let dto = json_of(&post_walk(&base, "/api/walk/restart", "{}"));
    assert_eq!(
        ("front", "card-w2", true, 0, 1),
        (
            dto["phase"].as_str().unwrap_or_default(),
            dto["card"]["id"].as_str().unwrap_or_default(),
            dto["topic_first"] == true,
            dto["position"].as_u64().unwrap_or(9),
            dto["total"].as_u64().unwrap_or(9),
        ),
        "restart: only the waiting item is served and the topic opens again: {dto}"
    );

    // a flip item takes no pick, opens its hint on the front only, reveals, then a hinted pass is
    // stored as Partial
    let card_hint = http(
        &base,
        "POST",
        "/api/walk/hint",
        &[
            ("Content-Type", "application/json"),
            ("X-Alix-Study-Revision", &walk_revision(&base)),
        ],
        br#"{"card":"card-w2"}"#,
    )
    .status;
    let revision_after_hint = walk_revision(&base);
    let picked = post_walk(&base, "/api/walk/choose", r#"{"index":0}"#).status;
    let revealed = json_of(&post_walk(&base, "/api/walk/reveal", "{}"));
    let late_hint = post_walk(&base, "/api/walk/hint", r#"{"card":"card-w2"}"#).status;
    assert_eq!(
        (204, 400, "answer", 409),
        (
            card_hint,
            picked,
            revealed["phase"].as_str().unwrap_or_default(),
            late_hint
        ),
        "flip item: the hint opens on the front (204), a pick is 400, reveal opens the answer, a hint on the answer is 409: {revealed}"
    );
    assert_eq!(
        revision_after_hint,
        revealed["study_revision"].as_u64().unwrap_or(0).to_string(),
        "hint and reveal do not bump the revision"
    );
    let dto = json_of(&post_walk(
        &base,
        "/api/walk/grade",
        r#"{"grade":"passed"}"#,
    ));
    assert_eq!(
        Some(alix::scheduler::Grade::Partial),
        open_deck_store(guard.dir(), "walk.md")
            .get("card-w2")
            .and_then(|state| state.walk_grade),
        "hinted pass: card-w2 is stored as Partial"
    );
    assert_eq!(
        ("done", 1, true),
        (
            dto["phase"].as_str().unwrap_or_default(),
            dto["position"].as_u64().unwrap_or(9),
            walked_ms(guard.dir(), "card-w2").is_some()
        ),
        "flip grade: card-w2 is walked and the got card-w1 is not served again: {dto}"
    );

    // the partly card-w2 waits: the next walk serves only it; once it is got, a full pass, oldest
    // first
    let dto = json_of(&post_walk(&base, "/api/walk/restart", "{}"));
    assert_eq!(
        ("card-w2", 1),
        (
            dto["card"]["id"].as_str().unwrap_or_default(),
            dto["total"].as_u64().unwrap_or(9)
        ),
        "waiting: only the partly item is served: {dto}"
    );
    post_walk(&base, "/api/walk/reveal", "{}");
    post_walk(&base, "/api/walk/grade", r#"{"grade":"passed"}"#);
    let dto = json_of(&post_walk(&base, "/api/walk/restart", "{}"));
    assert_eq!(
        ("card-w1", 2),
        (
            dto["card"]["id"].as_str().unwrap_or_default(),
            dto["total"].as_u64().unwrap_or(9)
        ),
        "full pass: both items, the longest-ago walked first: {dto}"
    );

    // a stale tab: every walk mutation echoing the revision from before a restart is refused
    let stale = walk_revision(&base);
    post_walk(&base, "/api/walk/restart", "{}");
    let fresh = walk_revision(&base);
    let index = correct_index(&json_of(&http(&base, "GET", "/api/walk", &[], &[])));
    let post_stale = |path: &str, json: &str| {
        http(
            &base,
            "POST",
            path,
            &[
                ("Content-Type", "application/json"),
                ("X-Alix-Study-Revision", &stale),
            ],
            json.as_bytes(),
        )
        .status
    };
    let stale_pick = post_stale("/api/walk/choose", &format!(r#"{{"index":{index}}}"#));
    let stale_reveal = post_stale("/api/walk/reveal", "{}");
    let stale_restart = post_stale("/api/walk/restart", "{}");
    let headerless = post_json(&base, "/api/walk/reveal", "{}").status;
    let polled = json_of(&http(&base, "GET", "/api/walk", &[], &[]));
    assert_eq!(
        (409, 409, 409, 400, "front", true, fresh.clone()),
        (
            stale_pick,
            stale_reveal,
            stale_restart,
            headerless,
            polled["phase"].as_str().unwrap_or_default(),
            polled["pick"].is_null(),
            walk_revision(&base)
        ),
        "stale tab: a stale pick, reveal and restart are 409, a headerless POST is 400, the walk and its revision are untouched: {polled}"
    );
    post_walk(
        &base,
        "/api/walk/choose",
        &format!(r#"{{"index":{index}}}"#),
    );
    let w1_before = walked_ms(guard.dir(), "card-w1");
    let stale_grade = post_stale("/api/walk/grade", r#"{"grade":"passed"}"#);
    let w1_after_stale_grade = walked_ms(guard.dir(), "card-w1");
    post_walk(&base, "/api/walk/grade", r#"{"grade":"passed"}"#);
    let stale_hint = post_stale("/api/walk/hint", r#"{"card":"card-w2"}"#);
    let fresh_hint = post_walk(&base, "/api/walk/hint", r#"{"card":"card-w2"}"#).status;
    assert_eq!(
        (409, w1_before, 409, 204),
        (stale_grade, w1_after_stale_grade, stale_hint, fresh_hint),
        "stale tab: a stale grade on the answer writes nothing, a stale hint on a hinted front is 409 where a fresh one opens"
    );

    // done
    post_walk(&base, "/api/walk/reveal", "{}");
    let done = json_of(&post_walk(
        &base,
        "/api/walk/grade",
        r#"{"grade":"passed"}"#,
    ));
    let stamps = (
        walked_ms(guard.dir(), "card-w1"),
        walked_ms(guard.dir(), "card-w2"),
    );
    let after = post_walk(&base, "/api/walk/grade", r#"{"grade":"passed"}"#).status;
    assert_eq!(
        (("done", 2, true), stamps),
        (
            (
                done["phase"].as_str().unwrap_or_default(),
                done["position"].as_u64().unwrap_or(9),
                done["card"].is_null()
            ),
            (
                walked_ms(guard.dir(), "card-w1"),
                walked_ms(guard.dir(), "card-w2")
            ),
        ),
        "done: one pass ends, a grade past the end ({after}) writes nothing: {done}"
    );

    // a trace deck and an unknown deck are refused
    assert_eq!(
        (400, 400),
        (
            post_json(&base, "/api/walk", r#"{"deck":"trace.md"}"#).status,
            post_json(&base, "/api/walk", r#"{"deck":"nope.md"}"#).status
        ),
        "refusals: a trace deck and an unknown deck are 400"
    );
    assert_eq!(
        200,
        http(&base, "GET", "/api/walk", &[], &[]).status,
        "refusals: a refused open leaves the running walk in place"
    );

    // opening a walk ends a review, and opening a review ends the walk
    assert_eq!(
        200,
        select_fixture(&base).status,
        "select: the review opens"
    );
    assert_eq!(
        (409, 409, 409),
        (
            http(&base, "GET", "/api/walk", &[], &[]).status,
            http(
                &base,
                "POST",
                "/api/walk/grade",
                &[("X-Alix-Study-Revision", "0")],
                br#"{"grade":"passed"}"#
            )
            .status,
            http(&base, "GET", "/api/walk/ask", &[], &[]).status
        ),
        "select: every walk route answers 409 once a review replaced the walk"
    );
    assert_eq!(
        200,
        post_json(&base, "/api/walk", r#"{"deck":"walk.md"}"#).status,
        "reopen: the walk opens again"
    );
    assert_eq!(
        409,
        post_gated(&base, "/api/grade", r#"{"grade":"passed"}"#).status,
        "reopen: the review is gone, so a grade is 409"
    );
    assert_eq!(
        (409, true),
        (
            post_json(&base, "/api/library/remove", r#"{"name":"walk.md"}"#).status,
            guard.dir().join("walk.md").exists()
        ),
        "removal: a running walk is a session, so removal is refused"
    );
    let left = json_of(&post_json(&base, "/api/walk/leave", "{}"));
    assert_eq!(
        (("review", "select"), 409),
        (
            (
                left["kind"].as_str().unwrap_or_default(),
                left["phase"].as_str().unwrap_or_default()
            ),
            http(&base, "GET", "/api/walk", &[], &[]).status
        ),
        "leave: the picker state returns and the walk is gone: {left}"
    );
}

const TUTORIAL_NAMED_DECK: &str = "---\nformat-version: 1\nid: \"deck-tutorialnamed\"\n---\n\
## a card in a deck named tutorial\nkept as an ordinary deck\n<!-- id: card-tutnamed1 -->\n";

fn spawn_tutorial_server(tutorial_base: &Path, ask_command: Option<&Path>) -> (String, Guard) {
    let tutorial_base = tutorial_base.to_path_buf();
    spawn_full_server_fixture(
        ask_command,
        |dir| {
            write_walk_deck(dir);
            std::fs::write(dir.join("tutorial.md"), TUTORIAL_NAMED_DECK).unwrap();
        },
        |opts| opts.tutorial_base = Some(tutorial_base),
    )
}

fn tutorial_card_ids() -> Vec<String> {
    parser::parse(alix::tutorial::TUTORIAL_FILE, alix::tutorial::TUTORIAL_DECK)
        .unwrap()
        .cards
        .iter()
        .map(|card| card.id().unwrap())
        .collect()
}

fn tutorial_number(dto: &serde_json::Value, ids: &[String]) -> usize {
    let item = dto["card"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("the walk serves no item: {dto}"));
    ids.iter()
        .position(|id| item == id || item.starts_with(&format!("{id}-")))
        .map(|index| index + 1)
        .unwrap_or_else(|| panic!("{item} is not a shipped tutorial card"))
}

fn walk_item(base: &str, dto: &serde_json::Value, grade: &str) -> serde_json::Value {
    let opened = if dto["mode"] == "choice" {
        let index = dto["choices"]
            .as_array()
            .and_then(|choices| choices.iter().position(|choice| choice == "Got it"))
            .unwrap_or_else(|| panic!("the pick offers Got it: {dto}"));
        post_walk(base, "/api/walk/choose", &format!(r#"{{"index":{index}}}"#)).status
    } else {
        post_walk(base, "/api/walk/reveal", "{}").status
    };
    let graded = post_walk(
        base,
        "/api/walk/grade",
        &format!(r#"{{"grade":"{grade}"}}"#),
    );
    assert_eq!(
        (200, 200),
        (opened, graded.status),
        "answer then grade {grade} on {}",
        dto["card"]["id"]
    );
    json_of(&graded)
}

#[test]
fn the_menu_tutorial_is_a_walk_outside_the_library() {
    let tutorial_home = TempDir::new().unwrap();
    let tutorial_base = tutorial_home.path().join("tutorial").join("default");
    let (base, guard) = spawn_tutorial_server(&tutorial_base, None);
    let ids = tutorial_card_ids();
    let listed_before = json_of(&http(&base, "GET", "/api/decks", &[], &[]));
    let decks_before = snapshot_dir(guard.dir());

    let opened = post_json(&base, "/api/tutorial", "");
    assert_eq!(
        200,
        opened.status,
        "open: {}",
        String::from_utf8_lossy(&opened.body)
    );
    let mut dto = json_of(&opened);
    assert_eq!(
        ("walk", true, 1, true, 9, true),
        (
            dto["kind"].as_str().unwrap_or_default(),
            dto["tutorial"] == true,
            tutorial_number(&dto, &ids),
            dto["topic_first"] == true,
            dto["total"].as_u64().unwrap_or_default(),
            tutorial_base.join(alix::tutorial::TUTORIAL_FILE).is_file(),
        ),
        "open: (kind, tutorial, first card, topic_first, total, deck in the base): {dto}"
    );

    for expected in 1..=5 {
        assert_eq!(
            expected,
            tutorial_number(&dto, &ids),
            "first sitting: the walk serves deck order: {dto}"
        );
        dto = walk_item(&base, &dto, if expected == 3 { "partly" } else { "passed" });
    }
    assert_eq!(
        200,
        post_json(&base, "/api/walk/leave", "{}").status,
        "first sitting: leave"
    );

    dto = json_of(&post_json(&base, "/api/tutorial", ""));
    assert_eq!(
        (6, true, true),
        (
            tutorial_number(&dto, &ids),
            dto["topic_first"] == true,
            dto["tutorial"] == true
        ),
        "resume: (first card, topic_first, tutorial): {dto}"
    );
    let mut served = Vec::new();
    while dto["phase"] != "done" {
        let number = tutorial_number(&dto, &ids);
        served.push(number);
        if number == 8 {
            let excerpt = &dto["card"]["citations"][0]["excerpt"];
            assert_eq!(
                Some(6),
                excerpt["lines"].as_array().map(Vec::len),
                "resume: the cited card resolves lines 1-6 of the sample: {dto}"
            );
        }
        dto = walk_item(&base, &dto, "passed");
    }
    assert_eq!(
        vec![6, 7, 8, 9, 3],
        served,
        "resume: the never-walked cards in deck order, then the partly card"
    );
    post_json(&base, "/api/walk/leave", "{}");

    let tutorial_store = alix::state::open_store(
        &tutorial_base.join(alix::tutorial::TUTORIAL_FILE),
        &tutorial_base,
    )
    .unwrap();
    let walked: Vec<Option<u64>> = ids
        .iter()
        .map(|id| tutorial_store.get(id).and_then(|state| state.walked_ms))
        .collect();
    assert!(
        walked.iter().all(Option::is_some),
        "full pass: the tutorial's own store holds every walk: {walked:?}"
    );
    let mut least_recent: Vec<usize> = (1..=ids.len()).collect();
    least_recent.sort_by_key(|&number| walked[number - 1]);
    assert_ne!(
        (1..=ids.len()).collect::<Vec<_>>(),
        least_recent,
        "full pass: the stored walks differ from deck order, so the order below discriminates"
    );
    dto = json_of(&post_json(&base, "/api/tutorial", ""));
    assert_eq!(
        (9, true),
        (
            dto["total"].as_u64().unwrap_or_default(),
            dto["topic_first"] == true
        ),
        "full pass: (total, topic_first): {dto}"
    );
    let mut served = Vec::new();
    while dto["phase"] != "done" {
        served.push(tutorial_number(&dto, &ids));
        dto = walk_item(&base, &dto, "passed");
    }
    assert_eq!(
        least_recent, served,
        "full pass: every card, least recently walked first"
    );
    post_json(&base, "/api/walk/leave", "{}");

    let listed_after = json_of(&http(&base, "GET", "/api/decks", &[], &[]));
    assert!(
        decks_before == snapshot_dir(guard.dir()),
        "library: the decks folder and its store are byte-identical after the tutorial"
    );
    assert_eq!(
        listed_before["recent"], listed_after["recent"],
        "library: the recent list is unchanged"
    );

    assert!(
        listed_after.to_string().contains("\"tutorial.md\""),
        "tutorial.md deck: the picker lists it: {listed_after}"
    );
    let base_before = snapshot_dir(&tutorial_base);
    let walked = json_of(&post_json(&base, "/api/walk", r#"{"deck":"tutorial.md"}"#));
    assert_eq!(
        (Some("card-tutnamed1"), true),
        (
            walked["card"]["id"].as_str(),
            walked.get("tutorial").is_none()
        ),
        "tutorial.md deck: walked as an ordinary deck: {walked}"
    );
    walk_item(&base, &walked, "passed");
    assert_eq!(
        (true, true),
        (
            walked_ms_in(guard.dir(), "tutorial.md", "card-tutnamed1").is_some(),
            base_before == snapshot_dir(&tutorial_base)
        ),
        "tutorial.md deck: (progress in the decks folder's store, the tutorial base untouched)"
    );
}

fn walked_ms_in(dir: &Path, deck: &str, card: &str) -> Option<u64> {
    open_deck_store(dir, deck)
        .get(card)
        .and_then(|state| state.walked_ms)
}

#[test]
fn law_no_personal_write_reaches_a_tutorial_walk() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let fake = fake_reply(scripts.path(), "## term?\ndefinition\n");
    let tutorial_home = TempDir::new().unwrap();
    let tutorial_base = tutorial_home.path().join("tutorial").join("default");
    let (base, _guard) = spawn_tutorial_server(&tutorial_base, Some(&fake));
    let rows = [
        ("/api/walk/ask/note", "{}"),
        ("/api/walk/ask/card/draft", "{}"),
        (
            "/api/walk/ask/card/create",
            r#"{"front":"a learner card","back":["its answer"]}"#,
        ),
    ];
    let ask = |label: &str| {
        let status = post_json(&base, "/api/walk/ask", r#"{"question":"why?"}"#).status;
        assert_eq!(200, status, "{label}: Ask is offered");
        poll_until(&base, "/api/walk/ask", |b| b["thinking"] == false);
    };

    assert_eq!(
        200,
        post_json(&base, "/api/walk", r#"{"deck":"walk.md"}"#).status,
        "ordinary: the walk opens"
    );
    ask("ordinary");
    for (path, body) in rows {
        let status = post_json(&base, path, body).status;
        assert_ne!(403, status, "ordinary: {path} passes the gate");
        poll_until(&base, "/api/walk/ask", |b| b["thinking"] == false);
    }

    assert_eq!(
        200,
        post_json(&base, "/api/tutorial", "").status,
        "stale tab: the tutorial opens"
    );
    let deck = tutorial_base.join(alix::tutorial::TUTORIAL_FILE);
    let before = std::fs::read(&deck).unwrap();
    let refused = post_json(&base, rows[2].0, rows[2].1);
    assert_eq!(
        (403, before),
        (refused.status, std::fs::read(&deck).unwrap()),
        "stale tab: create is refused without changing the tutorial deck"
    );

    ask("tutorial");
    for (path, body) in rows {
        let status = post_json(&base, path, body).status;
        assert_eq!(403, status, "tutorial: {path} is refused");
        poll_until(&base, "/api/walk/ask", |b| b["thinking"] == false);
    }
    let mut files: Vec<String> = std::fs::read_dir(&tutorial_base)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".md"))
        .collect();
    files.sort();
    assert_eq!(
        vec![alix::tutorial::TUTORIAL_FILE.to_string()],
        files,
        "tutorial: the base holds the deck and no sidecar"
    );
}

#[test]
fn tutorial_open_failures_share_one_body_without_touching_the_library() {
    let tutorial_home = TempDir::new().unwrap();
    let locked = tutorial_home.path().join("locked");
    std::fs::create_dir(&locked).unwrap();
    let tutorial_base = locked.join("tutorial").join("default");
    let (base, guard) = spawn_tutorial_server(&tutorial_base, None);
    let listed_before = json_of(&http(&base, "GET", "/api/decks", &[], &[]));
    let decks_before = snapshot_dir(guard.dir());

    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
    let resp = post_json(&base, "/api/tutorial", "");
    let walk = http(&base, "GET", "/api/walk", &[], &[]).status;
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();

    let listed_after = json_of(&http(&base, "GET", "/api/decks", &[], &[]));

    let progress_home = TempDir::new().unwrap();
    let progress_base = progress_home.path().join("tutorial").join("default");
    let deck_id = parser::parse(alix::tutorial::TUTORIAL_FILE, alix::tutorial::TUTORIAL_DECK)
        .unwrap()
        .deck_token
        .unwrap();
    let progress = alix::state::UserFiles::new(&progress_base).progress_for(&deck_id);
    std::fs::create_dir_all(progress.parent().unwrap()).unwrap();
    std::fs::write(&progress, "not json").unwrap();
    let (progress_server, _progress_guard) = spawn_tutorial_server(&progress_base, None);
    let progress_resp = post_json(&progress_server, "/api/tutorial", "");

    assert_eq!(
        (
            500,
            "the tutorial could not be opened",
            500,
            "the tutorial could not be opened",
            409,
        ),
        (
            resp.status,
            String::from_utf8_lossy(&resp.body).as_ref(),
            progress_resp.status,
            String::from_utf8_lossy(&progress_resp.body).as_ref(),
            walk
        ),
        "open: both failure paths use the public body and leave no walk"
    );
    assert!(
        decks_before == snapshot_dir(guard.dir()),
        "library: the decks folder and its store are byte-identical"
    );
    assert_eq!(
        listed_before["recent"], listed_after["recent"],
        "library: the recent list is unchanged"
    );
}

#[test]
fn law_every_other_session_transition_ends_a_running_walk() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let grades_path = scripts.path().join("grades");
    std::fs::write(
        &grades_path,
        r#"{"grades":[{"verdict":"pass","feedback":"good","missed":[]}]}"#,
    )
    .unwrap();
    let fake = branching_exam_cli(scripts.path(), &grades_path);
    let (base, _guard) = spawn_full_server_fixture(
        Some(&fake),
        |dir| {
            write_walk_deck(dir);
            write_exam_deck_fixture(dir);
        },
        |_| {},
    );
    prepare_exam(&base, r#"{"deck":"examws/examdeck.md"}"#);
    let transitions = [
        ("/api/select", r#"{"deck":"sample.md"}"#),
        ("/api/select", r#"{"deck":"trace.md"}"#),
        ("/api/browse", r#"{"deck":"sample.md"}"#),
        ("/api/deselect", "{}"),
        ("/api/exam/start", r#"{"deck":"examws/examdeck.md"}"#),
        ("/api/exam/close", "{}"),
        ("/api/augment/open", r#"{"deck":"sample.md"}"#),
        ("/api/trace/leave", "{}"),
        ("/api/reset", r#"{"deck":"sample.md"}"#),
        ("/api/walk/leave", "{}"),
    ];
    for (path, body) in transitions {
        let opened = post_json(&base, "/api/walk", r#"{"deck":"walk.md"}"#).status;
        let status = post_json(&base, path, body).status;
        let walk = http(&base, "GET", "/api/walk", &[], &[]).status;
        assert_eq!(
            (200, 200, 409),
            (opened, status, walk),
            "{path} {body}: (walk open, transition, walk poll) statuses"
        );
    }
}

#[test]
fn opening_a_walk_ends_an_active_augment_session() {
    let (base, _guard) = spawn_full_server_fixture(None, write_walk_deck, |_| {});

    assert_eq!(
        200,
        post_json(&base, "/api/augment/open", r#"{"deck":"sample.md"}"#).status,
        "the augment session opens"
    );
    assert_eq!(
        200,
        post_json(&base, "/api/walk", r#"{"deck":"walk.md"}"#).status,
        "the walk replaces it"
    );
    let augment_after_walk = http(&base, "GET", "/api/augment", &[], &[]).status;
    let stale_close = post_json(&base, "/api/augment/close", "{}").status;
    let walk_after_close = http(&base, "GET", "/api/walk", &[], &[]).status;
    assert_eq!(
        (409, 409, 200),
        (augment_after_walk, stale_close, walk_after_close),
        "opening a walk must end augment, and a stale augment close must not end the walk"
    );
}

#[test]
fn a_walked_items_image_is_served_while_walking() {
    const GIF: &[u8] = b"GIF89a\x01\0\x01\0";
    let (base, _guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        std::fs::write(dir.join("pixel.gif"), GIF).unwrap();
        std::fs::write(
            dir.join("image.md"),
            "---\nformat-version: 1\nid: \"deck-image\"\n---\n\
             ## Pixel\n![pixel](pixel.gif)\n<!-- id: card-pixel -->\n",
        )
        .unwrap();
    });

    let walk = json_of(&post_json(&base, "/api/walk", r#"{"deck":"image.md"}"#));
    let src = walk["card"]["images_back"][0]["src"]
        .as_str()
        .unwrap_or_else(|| panic!("the walked item's image has a URL: {walk}"));
    let image = http_without_token(&base, "GET", src, &[], &[]);
    assert_eq!(
        (200, GIF),
        (image.status, image.body.as_slice()),
        "{src}: the image route serves the walked item's image"
    );
}

#[test]
fn walk_ask_question_then_note_addresses_the_current_item() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let count = scripts.path().join("calls");
    let prompts = scripts.path().join("prompts");
    let fake = scripts.path().join("fake-walk-tutor");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\ncat >> {prompts}\necho x >> {count}\nif [ \"$(wc -l < {count})\" -gt 1 ]; then echo '- Paris sits on the Seine'; else echo 'a walk answer'; fi\n",
            count = count.display(),
            prompts = prompts.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (base, guard) = spawn_full_server_fixture(Some(&fake), write_walk_deck, |_| {});
    assert_eq!(
        409,
        post_json(&base, "/api/walk/ask", r#"{"question":"why?"}"#).status,
        "no walk: the tutor mirror is 409"
    );
    post_json(&base, "/api/walk", r#"{"deck":"walk.md"}"#);

    let resp = post_json(&base, "/api/walk/ask", r#"{"question":"why?"}"#);
    assert_eq!(200, resp.status, "ask: the question starts");
    let body = poll_until(&base, "/api/walk/ask", |b| b["thinking"] == false);
    let prompt = std::fs::read_to_string(&prompts).unwrap_or_default();
    assert_eq!(
        (1, true),
        (
            body["transcript"].as_array().map_or(0, Vec::len),
            prompt.contains("capital of France")
        ),
        "ask: one exchange about the current item: {body} prompt: {prompt}"
    );

    let resp = post_json(&base, "/api/walk/ask/note", "{}");
    assert_eq!(200, resp.status, "note: the condense starts");
    poll_until(&base, "/api/walk/ask", |b| b["thinking"] == false);
    let deck = std::fs::read_to_string(guard.dir().join("walk.md")).unwrap();
    let sidecar = std::fs::read_to_string(guard.dir().join("walk.local.md")).unwrap_or_default();
    let walk = json_of(&http(&base, "GET", "/api/walk", &[], &[]));
    assert_eq!(
        (false, true, true, true),
        (
            deck.contains("Paris sits on the Seine"),
            sidecar.contains("Paris sits on the Seine"),
            sidecar.contains("<!-- note: card-w1"),
            walk["card"]["note"]
                .to_string()
                .contains("Paris sits on the Seine")
        ),
        "note: the sidecar carries it for card-w1, the authored deck does not, and the served item shows it: {sidecar} {walk}"
    );
}

// ── Share / Receive (the "wormhole not installed" error phase) ───────────
//
// `wormhole` is installed on this dev machine but absent in CI, so a test
// relying on either presence or absence via the real `PATH` would be
// nondeterministic across environments. `with_empty_path` pins `PATH` to a
// directory that deliberately has no `wormhole`, so the spawn fails
// deterministically everywhere, hitting the same error-phase arm the real
// "not installed" case would.

#[test]
fn post_api_share_surfaces_an_install_hint_when_wormhole_is_not_on_path() {
    let empty = TempDir::new().unwrap();
    with_empty_path(empty.path(), || {
        let (base, _guard) = spawn_test_server();

        let resp = post_json(&base, "/api/share", "{}");

        assert_eq!(200, resp.status);
        let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!("error", body["phase"], "body: {body}");
        let err = body["error"].as_str().expect("an error message");
        assert!(
            err.contains("magic-wormhole installed"),
            "expected the install hint, got: {err}"
        );
    });
}

#[test]
fn post_api_share_reports_the_sources_it_left_out_and_carries_them_when_asked() {
    let empty = TempDir::new().unwrap();
    with_empty_path(empty.path(), || {
        let (base, _guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
            write_frozen_workspace(dir);
        });

        let omitted = post_json(&base, "/api/share", r#"{"deck":"frozen"}"#);
        assert_eq!(200, omitted.status);
        let body: serde_json::Value = serde_json::from_slice(&omitted.body).unwrap();
        assert_eq!(
            2, body["sources_omitted"],
            "by default both source files stay home: {body}"
        );

        let carried = post_json(
            &base,
            "/api/share",
            r#"{"deck":"frozen","with_sources":true}"#,
        );
        assert_eq!(200, carried.status);
        let body: serde_json::Value = serde_json::from_slice(&carried.body).unwrap();
        assert_eq!(
            0, body["sources_omitted"],
            "with_sources carries them, nothing left out: {body}"
        );
    });
}

#[test]
fn post_api_receive_surfaces_an_install_hint_when_wormhole_is_not_on_path() {
    let empty = TempDir::new().unwrap();
    with_empty_path(empty.path(), || {
        let (base, _guard) = spawn_test_server();

        let resp = post_json(&base, "/api/receive", r#"{"code":"7-alpha-bravo"}"#);

        assert_eq!(200, resp.status);
        let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!("error", body["phase"], "body: {body}");
        let err = body["error"].as_str().expect("an error message");
        assert!(
            err.contains("magic-wormhole installed"),
            "expected the install hint, got: {err}"
        );
    });
}

#[test]
fn get_api_share_with_no_share_in_flight_yields_409() {
    let (base, _guard) = spawn_test_server();

    let resp = http(&base, "GET", "/api/share", &[], &[]);

    assert_eq!(409, resp.status);
}

#[test]
fn get_api_receive_with_no_receive_in_flight_yields_409() {
    let (base, _guard) = spawn_test_server();

    let resp = http(&base, "GET", "/api/receive", &[], &[]);

    assert_eq!(409, resp.status);
}

#[test]
fn walk_ask_card_draft_then_create_mints_into_the_walked_decks_sidecar() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let fake = fake_reply(scripts.path(), "## term?\ndefinition\n");
    let (base, guard) = spawn_full_server_fixture(Some(&fake), write_walk_deck, |_| {});
    assert_eq!(
        (409, 409),
        (
            post_json(&base, "/api/walk/ask/card/draft", "{}").status,
            post_json(
                &base,
                "/api/walk/ask/card/create",
                r#"{"front":"f","back":["b"]}"#
            )
            .status,
        ),
        "no walk: draft and create are 409"
    );
    post_json(&base, "/api/walk", r#"{"deck":"walk.md"}"#);
    assert_eq!(
        200,
        post_json(&base, "/api/walk/ask", r#"{"question":"why?"}"#).status,
        "ask"
    );
    poll_until(&base, "/api/walk/ask", |b| b["thinking"] == false);

    let resp = post_json(&base, "/api/walk/ask/card/draft", "{}");
    assert_eq!(200, resp.status, "draft: starts");
    let body = poll_until(&base, "/api/walk/ask", |b| b["thinking"] == false);
    assert_eq!(
        ("term?", serde_json::json!(["definition"])),
        (
            body["draft"]["front"].as_str().unwrap_or_default(),
            body["draft"]["back"].clone()
        ),
        "draft: the drafted card is on the walk's tutor: {body}"
    );

    let resp = post_json(
        &base,
        "/api/walk/ask/card/create",
        r#"{"front":"edited term?","back":["edited definition"]}"#,
    );
    assert_eq!(
        200,
        resp.status,
        "create: {}",
        String::from_utf8_lossy(&resp.body)
    );
    let deck = std::fs::read_to_string(guard.dir().join("walk.md")).unwrap();
    let sidecar = std::fs::read_to_string(guard.dir().join("walk.local.md")).unwrap_or_default();
    assert_eq!(
        (false, true),
        (
            deck.contains("edited term?"),
            sidecar.contains("edited term?")
        ),
        "create: the posted card lands in the walked deck's sidecar, never the deck: {sidecar}"
    );
    let walked = alix::deck::Deck::load(guard.dir().join("walk.md")).unwrap();
    let capitals = walked.topic_ids()[1]
        .clone()
        .expect("the walk stamped the topic");
    assert!(
        sidecar.contains(&format!("<!-- topic: {capitals} -->\n<!-- id: card-")),
        "create: the card binds to the walked card's topic `{capitals}`: {sidecar}"
    );
}

// ── Ask: tutor "make this a card" (draft → create round-trip) ────────────

/// Like [`spawn_test_server`], but serves `[serve] audience = "kids"`, for the
/// `/api/ask/card/draft` and `/api/ask/card/create` refusal tests. The
/// audience gate in both handlers (`src/serve/mod.rs`) runs before the
/// "no active review" check, so no deck needs to be selected for these to 403.
fn spawn_kids_server() -> (String, Guard) {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("sample.md"), FIXTURE_DECK).unwrap();
    let store_path = state_root(dir.path());
    let store = open_instance_store(dir.path());
    let recent = RecentDecks::load(recent_path(dir.path()));
    let decks_root = dir.path().to_path_buf();

    let addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let server = serve::bind(addr).unwrap();
    let port = server.local_addr().port();
    let base = format!("http://127.0.0.1:{port}");
    let opts = review_options(&base, TEST_TOKEN);
    let opts = ReviewOptions {
        audience: Audience::Kids,
        cfg: AssembleConfig {
            pacing: Pacing {
                max_session: 10,
                new_cards_percent: 30,
            },
            instance_store: Some(store_path),
            ..opts.cfg
        },
        ..opts
    };

    let stop_handle = server.stop_handle();
    let handle = thread::spawn(move || {
        let _ = serve::run_review(store, recent, decks_root, server, opts);
    });

    (
        base,
        Guard {
            server: stop_handle,
            handle: Some(handle),
            dir,
        },
    )
}

/// The full tutor "make this a card" round trip against a real server: seed a
/// tutor exchange, draft a card from it, edit the draft, mint it, then prove
/// it is actually drillable (not just stored) by re-selecting the deck and
/// finding it in the queue. One `fake_reply` answers every CLI invocation
/// (the script ignores its own argv, see `fake_reply`'s doc), so the same
/// deck-format block serves both as the seeded question's answer (any
/// non-empty text does, for that step) and, reused for the draft call, as the
/// text `ask::parse_drafted_card` turns into a `DraftCardDto`.
#[test]
fn ask_card_draft_create_round_trips_a_learner_card_into_the_session() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let fake = fake_reply(scripts.path(), "## term?\ndefinition\n");
    let (base, _guard) = spawn_full_server(Some(&fake));
    select_fixture(&base);

    // Seed a tutor exchange so the transcript is non-empty before drafting.
    let resp = post_gated(&base, "/api/ask", r#"{"question":"why does this matter?"}"#);
    assert_eq!(200, resp.status);
    // The wait idiom this test reuses verbatim: `poll_until` (this file,
    // defined above at the `fn poll_until` declaration), a loop on the
    // `thinking` condition bounded by HANG_BUDGET, the same idiom
    // `exam_grade_on_a_fact_deck_walks_from_answering_to_a_passing_result_via_the_fake_backend`
    // already uses to wait on this exact kind of background ask/exam job.
    let body = poll_until(&base, "/api/ask", |b| !b["thinking"].as_bool().unwrap());
    assert_eq!(
        1,
        body["transcript"].as_array().unwrap().len(),
        "body: {body}"
    );

    // Draft a card from the conversation.
    let resp = post_gated(&base, "/api/ask/card/draft", "{}");
    assert_eq!(200, resp.status);
    let body = poll_until(&base, "/api/ask", |b| !b["thinking"].as_bool().unwrap());
    assert_eq!("term?", body["draft"]["front"], "body: {body}");
    assert_eq!(
        serde_json::json!(["definition"]),
        body["draft"]["back"],
        "body: {body}"
    );

    // Create the learner's edited version, deliberately different front/back
    // than the draft, to prove `/api/ask/card/create` mints what was posted,
    // not the draft still sitting on the ask DTO.
    let resp = post_gated(
        &base,
        "/api/ask/card/create",
        r#"{"front":"edited term?","back":["edited definition"]}"#,
    );
    // 200, not 201: alix's JSON responder always answers 200 on success (see
    // the handler's own comment, `src/serve/mod.rs`); "created" is expressed
    // by `CreateCardResp`'s shape, not the status line (documented in
    // docs/API.md §4.5).
    assert_eq!(
        200,
        resp.status,
        "body: {}",
        String::from_utf8_lossy(&resp.body)
    );
    let create_body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert!(create_body["id"].as_str().is_some(), "body: {create_body}");

    // Drillable, not just stored: cram-reselect (the same determinism idiom
    // `post_api_restart_rebuilds_the_queue_and_resets_session_stats` uses)
    // pulls every non-retired card into the queue regardless of due date. The
    // minted card is new, so it rides the new share beside the two fixture
    // cards and the drill introduces it like any other new card.
    let resp = post_json(&base, "/api/select", r#"{"deck":"sample.md","cram":true}"#);
    assert_eq!(200, resp.status);
    let mut body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(3, body["remaining"], "body: {body}");
    let mut steps = 0;
    while body["card"]["front"] != "edited term?" {
        steps += 1;
        assert!(
            steps <= 2,
            "the minted card is served within the sitting: {body}"
        );
        let route = if body["introducing"] == true {
            "/api/introduce"
        } else {
            "/api/grade"
        };
        let resp = post_gated(&base, route, r#"{"grade":"passed"}"#);
        assert_eq!(200, resp.status, "step {steps} via {route}");
        body = serde_json::from_slice(&resp.body).unwrap();
    }
    assert_eq!(
        true, body["introducing"],
        "the drill introduces a tutor-written card: {body}"
    );

    // And it's what `/api/state` reports too, not just the last response.
    let state = http(&base, "GET", "/api/state", &[], &[]);
    let state_body: serde_json::Value = serde_json::from_slice(&state.body).unwrap();
    assert_eq!(
        "edited term?", state_body["card"]["front"],
        "body: {state_body}"
    );

    // And the deck file is untouched: the minted card lives in the personal
    // file beside it.
    let deck_text = std::fs::read_to_string(_guard.dir().join("sample.md")).unwrap();
    assert!(
        !deck_text.contains("edited term?"),
        "the authored deck must never carry a minted card: {deck_text}"
    );
    let sidecar = std::fs::read_to_string(_guard.dir().join("sample.local.md")).expect("a sidecar");
    assert!(sidecar.contains("edited term?"), "sidecar: {sidecar}");
}

#[test]
fn ask_card_draft_and_create_are_refused_for_a_kids_audience() {
    let (base, _guard) = spawn_kids_server();

    let draft_resp = post_gated(&base, "/api/ask/card/draft", "{}");
    assert_eq!(403, draft_resp.status);

    let create_resp = post_gated(
        &base,
        "/api/ask/card/create",
        r#"{"front":"f","back":["b"]}"#,
    );
    assert_eq!(403, create_resp.status);

    for (path, body) in [
        ("/api/walk/ask/card/draft", "{}"),
        ("/api/walk/ask/card/create", r#"{"front":"f","back":["b"]}"#),
    ] {
        assert_eq!(
            403,
            post_json(&base, path, body).status,
            "{path}: kids are refused"
        );
    }
}

// ── Workspace deadline ───────────────────────────────────────────────────

/// Set, then clear, a workspace's deadline through `POST
/// /api/workspace/deadline`, checking both the file `set_deadline` writes and
/// the refreshed `/api/decks` payload the endpoint hands back in the same
/// round trip. Pins the catalog's date-arithmetic and workspace-gating path
/// (`deck_catalog`'s `is_ws.then(...)`) by reading the `deadline` readout back
/// off a real workspace after each write.
#[test]
fn workspace_deadline_set_and_clear_round_trip_through_the_file_and_the_decks_readout() {
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, write_workspace_fixture);

    // Set: 200, the file carries the key, and the refreshed decks payload
    // (returned inline, no second fetch needed) carries the readout.
    let resp = post_json(
        &base,
        "/api/workspace/deadline",
        r#"{"name":"ws","date":"2099-01-02"}"#,
    );
    assert_eq!(
        200,
        resp.status,
        "body: {}",
        String::from_utf8_lossy(&resp.body)
    );
    let local = std::fs::read_to_string(guard.dir().join("ws/alix.local.toml")).unwrap();
    assert!(
        local.contains("deadline = \"2099-01-02\""),
        "local: {local}"
    );
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    let ws = body["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["name"] == "ws")
        .unwrap_or_else(|| panic!("no `ws` workspace row in the response: {body}"));
    assert_eq!("2099-01-02", ws["deadline"]["date"], "row: {ws}");
    assert!(
        ws["deadline"]["days_left"].as_i64().unwrap() > 0,
        "row: {ws}"
    );
    assert!(ws["deadline"]["ready"].is_number(), "row: {ws}");
    assert!(ws["deadline"]["total"].is_number(), "row: {ws}");

    // A second fetch (not just the inline response) must agree: the readout
    // is really coming from the file, not a stale in-memory echo.
    let decks_resp = http(&base, "GET", "/api/decks", &[], &[]);
    let decks: serde_json::Value = serde_json::from_slice(&decks_resp.body).unwrap();
    let ws = decks["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["name"] == "ws")
        .unwrap();
    assert_eq!("2099-01-02", ws["deadline"]["date"], "row: {ws}");

    // Malformed date: 400, file untouched.
    let bad = post_json(
        &base,
        "/api/workspace/deadline",
        r#"{"name":"ws","date":"tomorrow"}"#,
    );
    assert_eq!(400, bad.status);
    let local = std::fs::read_to_string(guard.dir().join("ws/alix.local.toml")).unwrap();
    assert!(
        local.contains("deadline = \"2099-01-02\""),
        "local: {local}"
    );

    // Clear: 200, key gone, readout gone.
    let resp = post_json(
        &base,
        "/api/workspace/deadline",
        r#"{"name":"ws","date":null}"#,
    );
    assert_eq!(200, resp.status);
    let local = std::fs::read_to_string(guard.dir().join("ws/alix.local.toml")).unwrap();
    assert!(!local.contains("deadline"), "local: {local}");
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    let ws = body["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["name"] == "ws")
        .unwrap();
    assert!(ws["deadline"].is_null(), "row: {ws}");
}

/// A plain deck row and an unknown name each lack a directory to write a
/// deadline into: `resolve_row` only carries a `dir` on a container row
/// (`Resolved::Many`), so both fall into the same 400 as a malformed date.
#[test]
fn workspace_deadline_rejects_a_plain_deck_row_and_an_unknown_name() {
    let (base, _guard) = spawn_test_server_fixture(TEST_TOKEN, write_workspace_fixture);

    let resp = post_json(
        &base,
        "/api/workspace/deadline",
        r#"{"name":"sample.md","date":"2099-01-02"}"#,
    );
    assert_eq!(400, resp.status);

    let resp = post_json(
        &base,
        "/api/workspace/deadline",
        r#"{"name":"does-not-exist","date":"2099-01-02"}"#,
    );
    assert_eq!(400, resp.status);
}

/// The row-shape guard (`Resolved::Many { dir, .. } if is_workspace(&dir)`)
/// specifically rejects a `Resolved::Many` row that is NOT a workspace: a
/// plain folder of loose decks with no `alix.toml`. The previous rejection
/// test only covered `Resolved::One` and `Resolved::Unknown`, which hit the
/// same 400 fallback whether or not the `is_workspace` guard was even there;
/// this is the one that actually exercises it.
#[test]
fn workspace_deadline_rejects_a_plain_folder_that_is_not_a_workspace() {
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        write_workspace_fixture(dir);
        write_plain_folder_fixture(dir);
    });

    let resp = post_json(
        &base,
        "/api/workspace/deadline",
        r#"{"name":"plainfolder","date":"2099-01-02"}"#,
    );
    assert_eq!(400, resp.status);
    assert!(
        !guard.dir().join("plainfolder/alix.local.toml").is_file(),
        "a non-workspace folder must never get a deadline file written into it"
    );
}

/// A missing `date` key must be a 400 (a client bug), never treated the same
/// as an explicit `null` (the real clear signal). Sets a deadline first so a
/// wrongly-lenient parse (reading the missing key as `None`, same as
/// `null`) would be visible as a silent clear instead of just a bad status.
#[test]
fn workspace_deadline_with_a_missing_date_key_is_a_400_not_a_silent_clear() {
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, write_workspace_fixture);

    let resp = post_json(
        &base,
        "/api/workspace/deadline",
        r#"{"name":"ws","date":"2099-01-02"}"#,
    );
    assert_eq!(200, resp.status);

    let resp = post_json(&base, "/api/workspace/deadline", r#"{"name":"ws"}"#);
    assert_eq!(400, resp.status);

    let local = std::fs::read_to_string(guard.dir().join("ws/alix.local.toml")).unwrap();
    assert!(
        local.contains("deadline = \"2099-01-02\""),
        "a missing `date` key must not clear the deadline: local: {local}"
    );
}

/// `workspace::set_deadline` bails when `[review]` exists in the local
/// manifest but is not a table (e.g. a hand-edited `review = 5`); the route
/// must surface that as 500, not silently swallow it into a 200 or a 400.
#[test]
fn workspace_deadline_returns_500_when_the_local_manifest_has_a_non_table_review_key() {
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, write_workspace_fixture);
    std::fs::write(guard.dir().join("ws/alix.local.toml"), "review = 5\n").unwrap();

    let resp = post_json(
        &base,
        "/api/workspace/deadline",
        r#"{"name":"ws","date":"2099-01-02"}"#,
    );
    assert_eq!(500, resp.status);
}

// ── Remote (a paired phone's tutor + exam, /api/remote/*) ────────────────
//
// The desktop plays model backend for a paired phone's tutor and AI exam; the
// phone owns all state (transcript, mastery, cards) and resends it every
// call. THE IRON RULE this family exists to pin: nothing under
// `/api/remote/*` ever touches the server's own store beyond the bounded
// writes `remote_endpoints_never_write_the_server_store` names.

/// A fact deck with frozen sources alongside
/// `spawn_full_server`'s other fixtures: enough for the AI exam's
/// generate → answer → grade → remediate walk. One card is enough; the exam
/// grades the source, never the deck's own cards.
const EXAM_WS: &str = "examws";

/// A member of the `examws` workspace, with each `(file, text, topics)` frozen
/// as one of its sources.
fn write_sourced_member(
    dir: &Path,
    file: &str,
    text: &str,
    sources: &[(&str, &str, &[&str])],
) -> PathBuf {
    let ws = dir.join(EXAM_WS);
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "").unwrap();
    let deck = ws.join("decks").join(file);
    std::fs::write(&deck, text).unwrap();
    let live = dir.join("examlive");
    std::fs::create_dir_all(&live).unwrap();
    for (name, content, topics) in sources {
        std::fs::write(live.join(name), content).unwrap();
        alix::sources::commands::add(
            alix::sources::commands::AddRequest {
                deck: &deck,
                files: vec![live.join(name)],
                root: Some(("src".to_string(), live.clone())),
                key: None,
                topics: topics.iter().map(|topic| topic.to_string()).collect(),
            },
            &alix::config::ExamConfig::default(),
        )
        .unwrap();
    }
    deck
}

fn write_exam_deck_fixture(dir: &Path) {
    write_sourced_member(
        dir,
        "examdeck.md",
        "---\nformat-version: 1\nid: \"deck-examdeck\"\n---\n## c\na\n<!-- id: card-e1 -->\n",
        &[("examsource.txt", "c stands for a concept.\n", &[])],
    );
}

fn write_two_topic_exam_deck_with_a_passed(dir: &Path) {
    let deck = write_sourced_member(
        dir,
        "twosect.md",
        "---\nformat-version: 1\nid: \"deck-twosect\"\n---\n\
         # A\n<!-- id: topic-sa -->\n\n## a\n1\n<!-- id: card-sa1 -->\n\n\
         # B\n<!-- id: topic-sb -->\n\n## b\n2\n<!-- id: card-sb1 -->\n",
        &[(
            "examsource.txt",
            "a and b are concepts.\n",
            &["topic-sa", "topic-sb"],
        )],
    );
    let mut store = alix::state::open_store(&deck, &dir.join(EXAM_WS)).unwrap();
    let loaded = alix::deck::Deck::load(&deck).unwrap();
    let topic_a = alix::exam_status::examined_topics(&loaded)
        .into_iter()
        .find(|topic| topic.topic_id == "topic-sa")
        .expect("topic A is sourced");
    let record = alix::store::SittingRecord {
        topics: vec![alix::store::TopicRecord {
            topic_id: topic_a.topic_id,
            fingerprint: topic_a.fingerprint,
            pass: true,
        }],
        ..Default::default()
    };
    let start = alix::exam_status::sitting_start(&loaded, &store, 1, None);
    store.record_exam_result(&loaded, &record, 1, start.eligible, &start.stamp);
    store.save().unwrap();
}

#[test]
fn exam_start_honours_the_needs_work_filter_and_reports_per_topic_results() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let grades_path = scripts.path().join("grades");
    std::fs::write(
        &grades_path,
        r#"{"grades":[{"verdict":"pass","feedback":"ok","missed":[]}]}"#,
    )
    .unwrap();
    let fake = branching_exam_cli(scripts.path(), &grades_path);
    let (base, guard) =
        spawn_full_server_fixture(Some(&fake), write_two_topic_exam_deck_with_a_passed, |_| {});

    prepare_exam(
        &base,
        r#"{"deck":"examws/twosect.md","needs_work_only":true}"#,
    );
    let resp = post_json(&base, "/api/exam/start", r#"{"deck":"examws/twosect.md"}"#);
    assert_eq!(200, resp.status, "start");
    poll_until(&base, "/api/exam", |b| b["phase"] == "answering");
    post_json(&base, "/api/exam/grade", r#"{"text":"b"}"#);
    let body = poll_until(&base, "/api/exam", |b| b["phase"] == "results");

    let topics = body["topics"].as_array().expect("topics");
    assert_eq!(1, topics.len(), "only the topic needing work: {body}");
    assert_eq!("B", topics[0]["label"], "{body}");
    assert_eq!(
        serde_json::json!(["card-sb1"]),
        topics[0]["cards"],
        "{body}"
    );
    assert_eq!(true, topics[0]["pass"], "{body}");
    assert_eq!(
        false, body["full"],
        "a filtered sitting is not full: {body}"
    );
    assert_eq!(
        false, body["mastered"],
        "a filtered sitting is never mastered: {body}"
    );
    assert_eq!(
        serde_json::json!({"pass": 1, "partial": 0, "total": 1}),
        body["verdicts"],
        "{body}"
    );
    assert_eq!(0, body["grades"][0]["topic"], "{body}");

    post_json(&base, "/api/exam/close", "{}");
    let store = alix::state::open_store(
        &guard.dir().join("examws/decks/twosect.md"),
        &guard.dir().join(EXAM_WS),
    )
    .unwrap();
    assert_eq!(
        Some(true),
        store
            .topic_result("deck-twosect", "topic-sb")
            .map(|r| r.pass),
        "the examined topic's result is recorded"
    );
    assert!(
        store.deck_passed("deck-twosect"),
        "with A already passed, passing B passes the deck"
    );
    assert!(
        store.full_exam_result("deck-twosect").is_none(),
        "a filtered sitting never writes the count"
    );
}

#[test]
fn remote_exam_start_examines_topics_of_the_named_cards_reports_unknown_ids_and_writes_no_store() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let grades_path = scripts.path().join("grades");
    std::fs::write(
        &grades_path,
        r#"{"grades":[{"verdict":"pass","feedback":"ok","missed":[]}]}"#,
    )
    .unwrap();
    let fake = branching_exam_cli(scripts.path(), &grades_path);
    let (base, guard) =
        spawn_full_server_fixture(Some(&fake), write_two_topic_exam_deck_with_a_passed, |_| {});

    let resp = post_json(
        &base,
        "/api/remote/exam/start",
        r#"{"deck":"examws/twosect.md","cards":["card-sb1","card-gone"]}"#,
    );
    assert_eq!(200, resp.status, "start");
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(
        serde_json::json!(["card-gone"]),
        body["unknown_cards"],
        "{body}"
    );
    assert_eq!(
        "examws/twosect.md", body["deck"],
        "start: the sitting names its deck as the client did: {body}"
    );
    let sitting = body["sitting"].as_str().unwrap_or_default().to_string();
    let body = poll_until(&base, "/api/remote/exam", |b| b["phase"] == "ready");
    assert_eq!(
        "examws/twosect.md", body["deck"],
        "poll: the sitting names its deck as the client did: {body}"
    );
    let carried = get_json(
        &base,
        &format!("/api/remote/exam/carried?sitting={sitting}"),
    );
    let exam = &carried["exam"];

    let topics = exam["topics"].as_array().expect("topics");
    assert_eq!(1, topics.len(), "only the named card's topic: {exam}");
    assert_eq!("topic-sb", topics[0]["topic_id"], "{exam}");
    assert_eq!(
        serde_json::json!(["card-sb1"]),
        topics[0]["cards"],
        "{exam}"
    );
    assert_eq!(false, exam["full"], "{exam}");
    assert_eq!(
        serde_json::json!(["card-gone"]),
        exam["unknown_cards"],
        "{exam}"
    );

    close_exam(&base, &sitting);
    let store = alix::state::open_store(
        &guard.dir().join("examws/decks/twosect.md"),
        &guard.dir().join(EXAM_WS),
    )
    .unwrap();
    assert_eq!(
        None,
        store.topic_result("deck-twosect", "topic-sb"),
        "a remote sitting never writes the desktop store"
    );
}

/// A fake CLI for the exam family: branches on the prompt's JSON-shape
/// marker, mirroring `exam.rs`'s own `branching_cli` unit-test helper (not
/// reachable from this integration test, so replicated). `"grades"` reads
/// its reply from `grades_path` (a test can rewrite that file between calls
/// to vary the verdict across sittings); `"questions"` always answers with
/// one fixed question; anything else (a remediation call, or a tutor
/// ask/draft call) gets a one-card deck-format reply, which is valid input
/// for both: a tutor question stores it as-is, and remediation and
/// draft-parsing accept deck-format text.
fn branching_exam_cli(dir: &Path, grades_path: &Path) -> PathBuf {
    let path = dir.join("fake-claude");
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\ninput=$(cat)\n\
             printf '%s\\n' \"$input\" | grep -m1 '^Topic: ' >> {log}\n\
             case \"$input\" in\n\
             *'\"grades\"'*) cat {grades} ;;\n\
             *'\"questions\"'*) printf '%s' '{{\"questions\":[{{\"shape\":\"instance\",\"idea\":1,\"prompt\":\"Q1\",\"points\":[\"p1\"]}}]}}' ;;\n\
             *'\"ideas\"'*) printf '%s' '{{\"ideas\":[\"m\"]}}' ;;\n\
             *) printf '## term?\\ndefinition\\n' ;;\n\
             esac\n",
            grades = grades_path.display(),
            log = dir.join("topics.log").display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
fn remote_exam_start_stamps_a_card_added_after_initialization() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let grades_path = scripts.path().join("grades");
    std::fs::write(
        &grades_path,
        r#"{"grades":[{"verdict":"pass","feedback":"ok","missed":[]}]}"#,
    )
    .unwrap();
    let fake = branching_exam_cli(scripts.path(), &grades_path);
    let (base, guard) = spawn_full_server_fixture(Some(&fake), write_exam_deck_fixture, |_opts| {});
    let path = guard.dir().join("examws/decks/examdeck.md");
    let initialized = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!("{initialized}\n## new card\nnew answer\n")).unwrap();

    let response = post_json(
        &base,
        "/api/remote/exam/start",
        r#"{"deck":"examws/examdeck.md"}"#,
    );
    assert_eq!(200, response.status);

    let deck = alix::deck::Deck::load(&path).unwrap();
    assert!(
        deck.cards.iter().all(|card| card.id().is_some()),
        "exam start must stamp every examined card: {:?}",
        deck.cards.iter().map(|card| card.id()).collect::<Vec<_>>()
    );
}

/// Releases a fifo-gated fake CLI exactly once, on an explicit call or on
/// drop (including a panic unwind), so a failing assertion in a fifo-gated
/// test can never leave the fake CLI, and this file's global `EXEC_LOCK`,
/// wedged for the rest of the suite.
struct FifoRelease {
    path: PathBuf,
    released: bool,
}

impl FifoRelease {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            released: false,
        }
    }

    fn release(&mut self) {
        if !self.released {
            self.released = true;
            let _ = std::fs::write(&self.path, "go\n");
        }
    }
}

impl Drop for FifoRelease {
    fn drop(&mut self) {
        self.release();
    }
}

/// A round trip for a client-supplied card (no server session at all): ask a
/// question, poll to the settled answer, then a second turn (now with a
/// history entry) proves the slot is fully REPLACED rather than accumulating
/// or leaking the previous turn's answer while the new one is in flight.
#[test]
fn remote_ask_round_trips_an_answer_for_a_client_supplied_card() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let answer = "```rust\nfn answer() {\n    println!(\"four\");\n}\n```";
    let fake = fake_reply(scripts.path(), answer);
    let (base, _guard) = spawn_full_server(Some(&fake));

    let resp = post_json(
        &base,
        "/api/remote/ask",
        r#"{"card":{"deck_id":"deck-d1","card_id":"card-q1","subject":"sample.md","front":"2 + 2","back":["4"],"at":null},
            "history":[],"question":"why does this matter?"}"#,
    );
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(true, body["thinking"], "body: {body}");

    let body = poll_until(&base, "/api/remote/ask", |b| {
        !b["thinking"].as_bool().unwrap()
    });
    assert_eq!(answer, body["answer"], "body: {body}");
    assert_eq!("code", body["units"][0]["kind"], "body: {body}");
    assert_eq!(
        serde_json::json!(["fn answer() {", "    println!(\"four\");", "}"]),
        body["units"][0]["lines"],
        "body: {body}"
    );
    assert!(body["error"].is_null(), "body: {body}");

    // A second turn, with a history entry: the settled slot must be replaced
    // outright (thinking flips back to true in the POST's own response), not
    // left showing the first turn's answer until the new one lands.
    let resp = post_json(
        &base,
        "/api/remote/ask",
        r#"{"card":{"deck_id":"deck-d1","card_id":"card-q1","subject":"sample.md","front":"2 + 2","back":["4"],"at":null},
            "history":[{"q":"why does this matter?","a":"because it demonstrates addition"}],
            "question":"anything else?"}"#,
    );
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(true, body["thinking"], "body: {body}");

    let body = poll_until(&base, "/api/remote/ask", |b| {
        !b["thinking"].as_bool().unwrap()
    });
    assert_eq!(answer, body["answer"], "body: {body}");
    assert!(body["error"].is_null(), "body: {body}");
}

/// {#M6-ledger-row-1}: the backend call for a remote tutor turn runs on a
/// background thread, never inline in the request loop, so a second POST
/// while the first is still thinking answers 409 (never blocks waiting for
/// it), AND the loop stays live for every other endpoint the whole time. A
/// fifo-gated fake CLI parks the backend call open-endedly (past the stdin
/// drain, blocked reading a fifo nothing has written to yet) so the test can
/// make both assertions before ever letting the call finish.
#[test]
fn remote_ask_answers_409_while_a_turn_is_thinking_and_the_loop_stays_live() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let fifo = scripts.path().join("gate");
    assert!(
        std::process::Command::new("/usr/bin/mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success(),
        "mkfifo {fifo:?} failed"
    );
    let reply = scripts.path().join("reply");
    std::fs::write(&reply, "eventually").unwrap();
    let fake = scripts.path().join("fake-claude");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\ncat >/dev/null\ncat {} >/dev/null\ncat {}\n",
            fifo.display(),
            reply.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (base, _guard) = spawn_full_server(Some(&fake));

    let resp = post_json(
        &base,
        "/api/remote/ask",
        r#"{"card":{"deck_id":"deck-d1","card_id":"card-q1","subject":"sample.md","front":"2 + 2","back":["4"],"at":null},
            "history":[],"question":"why?"}"#,
    );
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(true, body["thinking"], "body: {body}");

    // From here on an assertion could panic; the fifo must still get released
    // so the parked child (and this test's `exec_lock`) never wedges the rest
    // of the suite.
    let mut release = FifoRelease::new(fifo.clone());

    let resp = post_json(
        &base,
        "/api/remote/ask",
        r#"{"card":{"deck_id":"deck-d1","card_id":"card-q1","subject":"sample.md","front":"2 + 2","back":["4"],"at":null},
            "history":[],"question":"again?"}"#,
    );
    assert_eq!(409, resp.status);
    assert!(resp.body.is_empty(), "body: {:?}", resp.body);

    let started = Instant::now();
    let resp = http(&base, "GET", "/api/version", &[], &[]);
    let elapsed = started.elapsed();
    assert_eq!(200, resp.status);
    assert!(
        elapsed < Duration::from_millis(500),
        "the request loop must not block on a parked backend call: {elapsed:?}"
    );

    release.release();
    poll_until(&base, "/api/remote/ask", |b| {
        !b["thinking"].as_bool().unwrap()
    });
}

#[test]
fn remote_draft_and_card_create_are_refused_for_the_kids_audience() {
    let (base, _guard) = spawn_kids_server();

    for path in [
        "/api/remote/ask/draft",
        "/api/remote/ask/card",
        "/api/tutorial",
    ] {
        let resp = post_json(&base, path, "{}");
        assert_eq!(403, resp.status, "{path}");
        assert!(resp.body.is_empty(), "{path}: body: {:?}", resp.body);
    }
}

/// A note-condense round trip: the fake CLI's reply carries bullet prefixes
/// and a fourth line past the three-line cap, so a `note` array of exactly
/// three CLEAN lines (no bullets) proves `extract_note_lines` ran
/// server-side, not just that the raw reply was echoed back.
#[test]
fn remote_note_round_trips_condensed_lines_capped_and_cleaned_server_side() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let fake = fake_reply(
        scripts.path(),
        "- first the key insight\n\
         * second worth rereading\n\
         third plain line\n\
         fourth line dropped by the cap",
    );
    let (base, _guard) = spawn_full_server(Some(&fake));

    let resp = post_json(
        &base,
        "/api/remote/ask/note",
        r#"{"card":{"deck_id":"deck-d1","card_id":"card-q1","subject":"sample.md","front":"2 + 2","back":["4"],"at":null},
            "history":[{"q":"why does this matter?","a":"because it demonstrates addition"},
                       {"q":"anything else?","a":"no, that covers it"}]}"#,
    );
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(true, body["thinking"], "body: {body}");

    let body = poll_until(&base, "/api/remote/ask", |b| {
        !b["thinking"].as_bool().unwrap()
    });
    assert_eq!(
        serde_json::json!([
            "first the key insight",
            "second worth rereading",
            "third plain line"
        ]),
        body["note"],
        "body: {body}"
    );
    assert!(body["answer"].is_null(), "body: {body}");
    assert!(body["draft"].is_null(), "body: {body}");
    assert!(body["error"].is_null(), "body: {body}");
}

#[test]
fn remote_note_rejects_empty_history_and_garbage_body_with_400() {
    let (base, _guard) = spawn_full_server(None);

    let resp = post_json(
        &base,
        "/api/remote/ask/note",
        r#"{"card":{"deck_id":"deck-d1","card_id":"card-q1","subject":"sample.md","front":"2 + 2","back":["4"],"at":null},"history":[]}"#,
    );
    assert_eq!(400, resp.status);
    assert!(resp.body.is_empty(), "body: {:?}", resp.body);

    let resp = post_json(&base, "/api/remote/ask/note", "not json");
    assert_eq!(400, resp.status);
    assert!(resp.body.is_empty(), "body: {:?}", resp.body);
}

/// `/api/remote/ask/note` shares the single `remote_ask` slot with
/// `/api/remote/ask` and `/api/remote/ask/draft`: a call into the slot while
/// a note is still thinking collides just like two overlapping questions do.
#[test]
fn remote_note_answers_409_while_a_call_is_thinking_in_the_shared_slot() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let fifo = scripts.path().join("gate");
    assert!(
        std::process::Command::new("/usr/bin/mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success(),
        "mkfifo {fifo:?} failed"
    );
    let reply = scripts.path().join("reply");
    std::fs::write(&reply, "eventually").unwrap();
    let fake = scripts.path().join("fake-claude");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\ncat >/dev/null\ncat {} >/dev/null\ncat {}\n",
            fifo.display(),
            reply.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (base, _guard) = spawn_full_server(Some(&fake));

    let resp = post_json(
        &base,
        "/api/remote/ask/note",
        r#"{"card":{"deck_id":"deck-d1","card_id":"card-q1","subject":"sample.md","front":"2 + 2","back":["4"],"at":null},
            "history":[{"q":"why?","a":"because"}]}"#,
    );
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(true, body["thinking"], "body: {body}");

    // From here on an assertion could panic; the fifo must still get released
    // so the parked child (and this test's `exec_lock`) never wedges the rest
    // of the suite.
    let mut release = FifoRelease::new(fifo.clone());

    let resp = post_json(
        &base,
        "/api/remote/ask",
        r#"{"card":{"deck_id":"deck-d1","card_id":"card-q1","subject":"sample.md","front":"2 + 2","back":["4"],"at":null},
            "history":[],"question":"again?"}"#,
    );
    assert_eq!(409, resp.status);
    assert!(resp.body.is_empty(), "body: {:?}", resp.body);

    release.release();
    poll_until(&base, "/api/remote/ask", |b| {
        !b["thinking"].as_bool().unwrap()
    });
}

/// Generates a deck from a URL and reads back the full deck text, mirroring
/// the web's `/api/generate` round trip but with no `dest` and no saved file:
/// `filename` is only a suggestion, `cards` is the finished text's own parsed
/// count.
#[test]
fn remote_generate_round_trips_deck_text_for_a_url() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let fake = fake_reply(
        scripts.path(),
        "---\nlink: https://example.org\n---\n## Q\nA\n",
    );
    let (base, _guard) = spawn_full_server(Some(&fake));

    let resp = post_json(
        &base,
        "/api/remote/generate",
        r#"{"url":"https://example.org"}"#,
    );
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("generating", body["phase"], "body: {body}");

    let body = poll_until(&base, "/api/remote/generate", |b| {
        b["phase"] != "generating"
    });
    assert_eq!("done", body["phase"], "body: {body}");
    let deck = body["deck"].as_str().expect("deck is a string");
    assert!(deck.contains("## Q"), "deck: {deck}");
    assert_eq!("example-org.md", body["filename"], "body: {body}");
    assert_eq!(1, body["cards"], "body: {body}");
    assert!(body["error"].is_null(), "body: {body}");
}

/// A second `POST` while a generation is thinking answers 409; once it
/// settles (confirmed via `GET`), a later `POST` is accepted again: the
/// same finished-but-unpolled-doesn't-409 idiom the tutor endpoints use.
#[test]
fn remote_generate_answers_409_while_thinking_then_a_later_post_after_settle_succeeds() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let fifo = scripts.path().join("gate");
    assert!(
        std::process::Command::new("/usr/bin/mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success(),
        "mkfifo {fifo:?} failed"
    );
    let reply = scripts.path().join("reply");
    std::fs::write(&reply, "## Q\nA\n").unwrap();
    let fake = scripts.path().join("fake-claude");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\ncat >/dev/null\ncat {} >/dev/null\ncat {}\n",
            fifo.display(),
            reply.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (base, _guard) = spawn_full_server(Some(&fake));

    let resp = post_json(
        &base,
        "/api/remote/generate",
        r#"{"url":"https://example.org"}"#,
    );
    assert_eq!(200, resp.status);
    let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!("generating", body["phase"], "body: {body}");

    // From here on an assertion could panic; the fifo must still get released
    // so the parked child (and this test's `exec_lock`) never wedges the rest
    // of the suite.
    let mut release = FifoRelease::new(fifo.clone());

    let resp = post_json(
        &base,
        "/api/remote/generate",
        r#"{"url":"https://example.org"}"#,
    );
    assert_eq!(409, resp.status);
    assert!(resp.body.is_empty(), "body: {:?}", resp.body);

    release.release();
    let body = poll_until(&base, "/api/remote/generate", |b| {
        b["phase"] != "generating"
    });
    assert_eq!("done", body["phase"], "body: {body}");

    let resp = post_json(
        &base,
        "/api/remote/generate",
        r#"{"url":"https://example.org"}"#,
    );
    assert_eq!(200, resp.status, "a settled job must not 409 the next POST");
}

#[test]
fn remote_generate_rejects_a_non_http_url_and_a_missing_url_with_400() {
    let (base, _guard) = spawn_full_server(None);

    let resp = post_json(
        &base,
        "/api/remote/generate",
        r#"{"url":"file:///etc/passwd"}"#,
    );
    assert_eq!(400, resp.status);
    assert!(resp.body.is_empty(), "body: {:?}", resp.body);

    let resp = post_json(&base, "/api/remote/generate", r#"{"guidance":"only"}"#);
    assert_eq!(400, resp.status);
    assert!(resp.body.is_empty(), "body: {:?}", resp.body);
}

const EXAM_DESK: &str = "/api/remote/exam";
const EXAM_START: &str = "/api/remote/exam/start";
const EXAM_CARRIED: &str = "/api/remote/exam/carried";
const EXAM_CLOSE: &str = "/api/remote/exam/close";
const EXAM_DECK_START: &str = r#"{"deck":"examws/examdeck.md"}"#;
const EXAM_PROMPT: &str = "question-one?";
const EXAM_POINT: &str = "key-point-one";
const OTHER_SITTING: &str = "sitting-other";

/// A fake model for the generation desk. Every call appends a line to
/// `calls.log`; while `hold` exists a call parks on the `gate` fifo, which
/// this value keeps open read-write so a release is never lost and an open
/// never blocks; while `fail` exists a call answers with text no generator
/// accepts.
struct ExamModel {
    dir: TempDir,
    gate: std::fs::File,
    fake: PathBuf,
}

impl ExamModel {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let gate_path = dir.path().join("gate");
        mkfifo_at(&gate_path);
        let gate = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&gate_path)
            .expect("a fifo opens read-write without a reader");
        let fake = dir.path().join("fake-claude");
        let at = |name: &str| dir.path().join(name).display().to_string();
        let questions = serde_json::json!({"questions": [{
            "shape": "instance", "idea": 1, "prompt": EXAM_PROMPT, "points": [EXAM_POINT]
        }]})
        .to_string();
        std::fs::write(dir.path().join("questions"), questions).unwrap();
        std::fs::write(dir.path().join("ideas"), r#"{"ideas":["m"]}"#).unwrap();
        std::fs::write(
            &fake,
            format!(
                "#!/bin/sh\nPATH=/usr/bin:/bin\ninput=$(cat)\n\
                 printf 'call\\n' >> {calls}\n\
                 if [ -e {hold} ]; then read _ < {gate}; fi\n\
                 if [ -e {fail} ]; then printf 'no exam here'; exit 0; fi\n\
                 case \"$input\" in\n\
                 *'\"questions\"'*) cat {questions} ;;\n\
                 *'\"ideas\"'*) cat {ideas} ;;\n\
                 *) printf 'unexpected call' ;;\n\
                 esac\n",
                calls = at("calls.log"),
                hold = at("hold"),
                gate = gate_path.display(),
                fail = at("fail"),
                questions = at("questions"),
                ideas = at("ideas"),
            ),
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        Self { dir, gate, fake }
    }

    fn switch(&self, name: &str, on: bool) {
        let path = self.dir.path().join(name);
        if on {
            std::fs::write(path, "").unwrap();
        } else if path.exists() {
            std::fs::remove_file(path).unwrap();
        }
    }

    fn hold(&self, on: bool) {
        self.switch("hold", on);
    }

    fn fail(&self, on: bool) {
        self.switch("fail", on);
    }

    fn release(&self) {
        let _ = std::fs::remove_file(self.dir.path().join("hold"));
        let _ = (&self.gate).write_all(b"go\ngo\ngo\ngo\n");
    }

    fn calls(&self) -> usize {
        std::fs::read_to_string(self.dir.path().join("calls.log"))
            .unwrap_or_default()
            .lines()
            .count()
    }
}

impl Drop for ExamModel {
    fn drop(&mut self) {
        self.release();
    }
}

/// Makes a folder read-only until restored, on an explicit call or on drop
/// (including a panic unwind).
struct ReadOnlyFolder {
    path: PathBuf,
}

impl ReadOnlyFolder {
    fn new(path: &Path) -> Self {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o555)).unwrap();
        Self {
            path: path.to_path_buf(),
        }
    }

    fn restore(&self) {
        let _ = std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o755));
    }
}

impl Drop for ReadOnlyFolder {
    fn drop(&mut self) {
        self.restore();
    }
}

fn exam_file(dir: &Path) -> PathBuf {
    alix::state::UserFiles::new(state_root(dir)).exam_kept()
}

fn exam_desk_server(model: &ExamModel) -> (String, Guard) {
    spawn_full_server_fixture(Some(&model.fake), write_exam_deck_fixture, |_| {})
}

fn settled_generation(base: &str) -> serde_json::Value {
    poll_until(base, EXAM_DESK, |b| b["thinking"] == false)
}

fn carried_of(base: &str, sitting: &str) -> HttpResp {
    http(
        base,
        "GET",
        &format!("{EXAM_CARRIED}?sitting={sitting}"),
        &[],
        &[],
    )
}

fn close_exam(base: &str, sitting: &str) -> HttpResp {
    post_json(
        base,
        EXAM_CLOSE,
        &serde_json::json!({ "sitting": sitting }).to_string(),
    )
}

fn start_exam(base: &str, cell: &str) -> String {
    let resp = post_json(base, EXAM_START, EXAM_DECK_START);
    assert_eq!(
        200, resp.status,
        "{cell}: setup start, status {}",
        resp.status
    );
    let reply: serde_json::Value = serde_json::from_slice(&resp.body).unwrap_or_default();
    reply["sitting"].as_str().unwrap_or_default().to_string()
}

fn carried_exam_for(sitting: &str) -> alix::exam_carried::CarriedExam {
    use alix::exam_carried::{CarriedExam, CarriedQuestion, CarriedTopic, Shape};
    CarriedExam {
        version: 1,
        sitting: sitting.to_string(),
        deck: "examws/examdeck.md".to_string(),
        strictness: alix::config::Strictness::Balanced,
        full: true,
        unknown_cards: Vec::new(),
        topics: vec![CarriedTopic {
            topic_id: "topic-raced".to_string(),
            fingerprint: "raced-fingerprint".to_string(),
            label: "Raced".to_string(),
            cards: vec!["card-e1".to_string()],
        }],
        questions: vec![CarriedQuestion {
            topic_id: "topic-raced".to_string(),
            idea: 0,
            prompt: "raced?".to_string(),
            points: vec!["a raced point".to_string()],
            shape: Shape::Instance,
            mental_model: String::new(),
        }],
        ideas: alix::exam_ideas::IdeasDocument::default(),
    }
}

#[derive(Clone, Copy, Debug)]
enum GenerationState {
    Idle,
    Generating,
    Failed,
    Ready,
}

#[derive(Clone, Copy, Debug)]
enum GenerationRow {
    Start,
    Poll,
    CarriedOwn,
    CarriedOther,
    CloseOwn,
    CloseOther,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum GenerationAfter {
    Idle,
    Generating,
    Failed,
    Ready,
    Started,
}

fn drive_generation_desk(
    base: &str,
    model: &ExamModel,
    state: GenerationState,
    cell: &str,
) -> String {
    match state {
        GenerationState::Idle => "sitting-own".to_string(),
        GenerationState::Generating => {
            model.hold(true);
            let sitting = start_exam(base, cell);
            poll_until(base, "/api/version", |_| model.calls() == 1);
            sitting
        }
        GenerationState::Failed => {
            model.fail(true);
            let sitting = start_exam(base, cell);
            poll_until(base, EXAM_DESK, |b| b["error"].is_string());
            model.fail(false);
            sitting
        }
        GenerationState::Ready => {
            let sitting = start_exam(base, cell);
            poll_until(base, EXAM_DESK, |b| b["phase"] == "ready");
            sitting
        }
    }
}

fn send_generation_row(base: &str, row: GenerationRow, own: &str) -> HttpResp {
    match row {
        GenerationRow::Start => post_json(base, EXAM_START, EXAM_DECK_START),
        GenerationRow::Poll => http(base, "GET", EXAM_DESK, &[], &[]),
        GenerationRow::CarriedOwn => carried_of(base, own),
        GenerationRow::CarriedOther => carried_of(base, OTHER_SITTING),
        GenerationRow::CloseOwn => close_exam(base, own),
        GenerationRow::CloseOther => close_exam(base, OTHER_SITTING),
    }
}

fn assert_generation_desk(
    cell: &str,
    poll: &serde_json::Value,
    after: GenerationAfter,
    own: &str,
    started: &serde_json::Value,
) {
    let (phase, sitting, error) = match after {
        GenerationAfter::Idle => ("idle", serde_json::Value::Null, false),
        GenerationAfter::Generating => ("generating", own.into(), false),
        GenerationAfter::Failed => ("generating", own.into(), true),
        GenerationAfter::Ready => ("ready", own.into(), false),
        GenerationAfter::Started => ("generating", started.clone(), false),
    };
    assert_eq!(phase, poll["phase"], "{cell}: phase: {poll}");
    assert_eq!(sitting, poll["sitting"], "{cell}: sitting: {poll}");
    assert_eq!(error, poll["error"].is_string(), "{cell}: error: {poll}");
    if after == GenerationAfter::Started {
        assert!(
            started.is_string() && *started != own,
            "{cell}: a new sitting, not {own}: {poll}"
        );
    }
}

#[test]
fn the_generation_desk_answers_every_request_in_every_state_as_tabled() {
    use GenerationAfter::{Failed, Generating, Idle as NowIdle, Ready, Started as NewGenerating};
    use GenerationRow::*;
    use GenerationState::{
        Failed as WasFailed, Generating as WasGenerating, Idle as WasIdle, Ready as WasReady,
    };
    let _lock = exec_lock();
    let table: [(GenerationRow, GenerationState, u16, GenerationAfter, bool); 24] = [
        (Start, WasIdle, 200, NewGenerating, false),
        (Poll, WasIdle, 200, NowIdle, false),
        (CarriedOwn, WasIdle, 404, NowIdle, false),
        (CarriedOther, WasIdle, 404, NowIdle, false),
        (CloseOwn, WasIdle, 200, NowIdle, false),
        (CloseOther, WasIdle, 200, NowIdle, false),
        (Start, WasGenerating, 409, Generating, false),
        (Poll, WasGenerating, 200, Generating, false),
        (CarriedOwn, WasGenerating, 404, Generating, false),
        (CarriedOther, WasGenerating, 404, Generating, false),
        (CloseOwn, WasGenerating, 200, NowIdle, false),
        (CloseOther, WasGenerating, 200, Generating, false),
        (Start, WasFailed, 200, NewGenerating, false),
        (Poll, WasFailed, 200, Failed, false),
        (CarriedOwn, WasFailed, 404, Failed, false),
        (CarriedOther, WasFailed, 404, Failed, false),
        (CloseOwn, WasFailed, 200, NowIdle, false),
        (CloseOther, WasFailed, 200, Failed, false),
        (Start, WasReady, 200, NewGenerating, false),
        (Poll, WasReady, 200, Ready, true),
        (CarriedOwn, WasReady, 200, Ready, true),
        (CarriedOther, WasReady, 404, Ready, true),
        (CloseOwn, WasReady, 200, NowIdle, false),
        (CloseOther, WasReady, 200, Ready, true),
    ];
    for (row, state, status, after, file) in table {
        let cell = format!("{row:?} on {state:?}");
        let model = ExamModel::new();
        let (base, guard) = exam_desk_server(&model);
        let own = drive_generation_desk(&base, &model, state, &cell);
        model.hold(true);
        let resp = send_generation_row(&base, row, &own);
        let poll = get_json(&base, EXAM_DESK);
        let file_exists = exam_file(guard.dir()).exists();
        model.release();
        settled_generation(&base);
        let reply = reply_of(&resp).unwrap_or_default();
        assert_eq!(status, resp.status, "{cell}: status");
        assert_generation_desk(&cell, &poll, after, &own, &reply["sitting"]);
        assert_eq!(file, file_exists, "{cell}: the exam file exists");
        if matches!(row, CarriedOwn) && status == 200 {
            assert_eq!(own, reply["exam"]["sitting"], "{cell}: the exam's sitting");
            assert_eq!(
                serde_json::json!([EXAM_POINT]),
                reply["exam"]["questions"][0]["points"],
                "{cell}: the exam carries its key points: {reply}"
            );
            assert_eq!(
                reply["exam"]["questions"].as_array().map(Vec::len),
                reply["questions_units"].as_array().map(Vec::len),
                "{cell}: one question unit list per question: {reply}"
            );
        }
    }

    for (cell, row) in [
        (
            "a start on a ready desk whose exam folder is read-only",
            Start,
        ),
        (
            "a close of a ready desk's sitting whose exam folder is read-only",
            CloseOwn,
        ),
    ] {
        let model = ExamModel::new();
        let (base, guard) = exam_desk_server(&model);
        let own = drive_generation_desk(&base, &model, WasReady, cell);
        let path = exam_file(guard.dir());
        let read_only = ReadOnlyFolder::new(path.parent().unwrap());
        model.hold(true);
        let resp = send_generation_row(&base, row, &own);
        let poll = get_json(&base, EXAM_DESK);
        let file_exists = path.exists();
        read_only.restore();
        model.release();
        settled_generation(&base);
        assert_eq!(500, resp.status, "{cell}: status");
        assert_generation_desk(cell, &poll, Ready, &own, &serde_json::Value::Null);
        assert!(file_exists, "{cell}: the exam file is still there");
    }

    let cell = "a close of a generating sitting whose raced exam file cannot be removed";
    let model = ExamModel::new();
    let (base, guard) = exam_desk_server(&model);
    let own = drive_generation_desk(&base, &model, WasGenerating, cell);
    let path = exam_file(guard.dir());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    carried_exam_for(&own).save(&path).unwrap();
    let read_only = ReadOnlyFolder::new(path.parent().unwrap());
    let resp = close_exam(&base, &own);
    let poll = get_json(&base, EXAM_DESK);
    let file_exists = path.exists();
    read_only.restore();
    model.release();
    settled_generation(&base);
    let (base, _guard) = restart_full_server(guard, Some(&model.fake));
    let restarted = get_json(&base, EXAM_DESK);
    assert_eq!(500, resp.status, "{cell}: status");
    assert_generation_desk(cell, &poll, Ready, &own, &serde_json::Value::Null);
    assert!(file_exists, "{cell}: the exam file is still there");
    assert_generation_desk(
        &format!("{cell}, after a restart"),
        &restarted,
        Ready,
        &own,
        &serde_json::Value::Null,
    );

    let cell = "a start whose deck checks fail on a ready desk";
    let model = ExamModel::new();
    let (base, guard) = exam_desk_server(&model);
    let own = drive_generation_desk(&base, &model, WasReady, cell);
    let path = exam_file(guard.dir());
    let file_before = std::fs::read(&path).ok();
    let resp = post_json(&base, EXAM_START, r#"{"deck":"sample.md"}"#);
    let poll = get_json(&base, EXAM_DESK);
    let file_after = std::fs::read(&path).ok();
    assert_eq!(409, resp.status, "{cell}: status");
    assert_generation_desk(cell, &poll, Ready, &own, &serde_json::Value::Null);
    assert!(
        file_before.is_some(),
        "{cell}: setup, the exam file is there"
    );
    assert_eq!(
        file_before, file_after,
        "{cell}: the exam file is there and byte-identical"
    );

    for (cell, method, path, body, status) in [
        (
            "a carried request without a sitting",
            "GET",
            EXAM_CARRIED,
            "",
            400,
        ),
        (
            "a close without a readable body",
            "POST",
            EXAM_CLOSE,
            "not json",
            400,
        ),
    ] {
        let model = ExamModel::new();
        let (base, guard) = exam_desk_server(&model);
        let own = drive_generation_desk(&base, &model, WasReady, cell);
        let before = get_json(&base, EXAM_DESK);
        let resp = http(
            &base,
            method,
            path,
            &[("Content-Type", "application/json")],
            body.as_bytes(),
        );
        let poll = get_json(&base, EXAM_DESK);
        let file_exists = exam_file(guard.dir()).exists();
        assert_eq!(status, resp.status, "{cell}: status");
        assert_eq!(
            before, poll,
            "{cell}: the following poll shows the same desk"
        );
        assert_generation_desk(cell, &poll, Ready, &own, &serde_json::Value::Null);
        assert!(file_exists, "{cell}: the exam file is still there");
    }

    let cell = "a carried request after a generation ended unpolled";
    let model = ExamModel::new();
    let (base, guard) = exam_desk_server(&model);
    let own = start_exam(&base, cell);
    let path = exam_file(guard.dir());
    poll_until(&base, "/api/version", |_| path.exists());
    let started = Instant::now();
    let mut resp = carried_of(&base, &own);
    while resp.status == 404 && started.elapsed() < HANG_BUDGET {
        resp = carried_of(&base, &own);
    }
    assert_eq!(200, resp.status, "{cell}: status");

    let cell = "a start after a generation ended unpolled";
    let model = ExamModel::new();
    let (base, guard) = exam_desk_server(&model);
    let own = start_exam(&base, cell);
    let path = exam_file(guard.dir());
    poll_until(&base, "/api/version", |_| path.exists());
    model.hold(true);
    let started = Instant::now();
    let mut resp = post_json(&base, EXAM_START, EXAM_DECK_START);
    while resp.status == 409 && started.elapsed() < HANG_BUDGET {
        resp = post_json(&base, EXAM_START, EXAM_DECK_START);
    }
    let poll = get_json(&base, EXAM_DESK);
    model.release();
    settled_generation(&base);
    let reply = reply_of(&resp).unwrap_or_default();
    assert_eq!(200, resp.status, "{cell}: status");
    assert_generation_desk(cell, &poll, NewGenerating, &own, &reply["sitting"]);
}

#[test]
fn a_close_that_races_the_keep_leaves_no_exam_file_and_an_idle_desk_after_a_restart() {
    let _lock = exec_lock();
    let model = ExamModel::new();
    let (base, guard) = exam_desk_server(&model);
    let own = drive_generation_desk(&base, &model, GenerationState::Generating, "setup");
    let path = exam_file(guard.dir());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    carried_exam_for(&own).save(&path).unwrap();

    let carried = carried_of(&base, &own);
    let resp = close_exam(&base, &own);
    let poll = get_json(&base, EXAM_DESK);
    let file_exists = path.exists();
    model.release();
    settled_generation(&base);
    let (base, _guard) = restart_full_server(guard, Some(&model.fake));
    let restarted = get_json(&base, EXAM_DESK);

    assert_eq!(
        404, carried.status,
        "before the close: a generating desk hands nothing over, file or not"
    );
    assert_eq!(200, resp.status, "close: status");
    assert!(!file_exists, "close: the raced exam file is removed");
    let none = serde_json::Value::Null;
    assert_generation_desk("close", &poll, GenerationAfter::Idle, &own, &none);
    assert_generation_desk(
        "after a restart",
        &restarted,
        GenerationAfter::Idle,
        &own,
        &none,
    );
}

#[test]
fn a_ready_exam_survives_a_restart_and_a_deleted_deck_with_equal_question_units() {
    let _lock = exec_lock();
    let model = ExamModel::new();
    let (base, guard) = exam_desk_server(&model);
    let own = drive_generation_desk(&base, &model, GenerationState::Ready, "step 1");
    let before = carried_of(&base, &own);
    assert_eq!(200, before.status, "step 1: the ready exam is handed over");
    let before: serde_json::Value = serde_json::from_slice(&before.body).unwrap();

    std::fs::remove_file(guard.dir().join(EXAM_WS).join("decks").join("examdeck.md")).unwrap();
    let (base, _guard) = restart_full_server(guard, Some(&model.fake));
    let poll = get_json(&base, EXAM_DESK);
    assert_generation_desk(
        "step 2: after a restart without the deck",
        &poll,
        GenerationAfter::Ready,
        &own,
        &serde_json::Value::Null,
    );
    let after = carried_of(&base, &own);
    assert_eq!(
        200, after.status,
        "step 3: the restored exam is handed over"
    );
    let after: serde_json::Value = serde_json::from_slice(&after.body).unwrap();
    assert_eq!(
        before["questions_units"], after["questions_units"],
        "step 3: the question units are the same before and after"
    );
    assert_eq!(
        before["exam"], after["exam"],
        "step 3: the exam is the same before and after"
    );
}

#[test]
fn an_unreadable_exam_file_leaves_the_desk_idle_and_the_next_generation_replaces_it() {
    let _lock = exec_lock();
    let model = ExamModel::new();
    let (base, guard) = spawn_full_server_fixture(
        Some(&model.fake),
        |dir| {
            write_exam_deck_fixture(dir);
            let path = exam_file(dir);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "not an exam").unwrap();
        },
        |_opts| {},
    );
    let path = exam_file(guard.dir());
    let idle = get_json(&base, EXAM_DESK);
    assert_generation_desk(
        "step 1: the server starts",
        &idle,
        GenerationAfter::Idle,
        "",
        &serde_json::Value::Null,
    );
    assert_eq!(
        Some("not an exam".to_string()),
        std::fs::read_to_string(&path).ok(),
        "step 1: the unreadable file is left in place"
    );

    let own = drive_generation_desk(&base, &model, GenerationState::Ready, "step 2");
    let kept = alix::exam_carried::CarriedExam::load(&path);
    assert_eq!(
        Some(own.as_str()),
        kept.as_ref()
            .ok()
            .and_then(|exam| exam.as_ref())
            .map(|exam| exam.sitting.as_str()),
        "step 2: the next generation replaced the file with its own exam: {kept:?}"
    );
}

#[test]
fn a_generation_that_cannot_write_its_file_is_failed_and_reports_why() {
    let _lock = exec_lock();
    let model = ExamModel::new();
    let (base, guard) = spawn_full_server_fixture(
        Some(&model.fake),
        |dir| {
            write_exam_deck_fixture(dir);
            let blocked = exam_file(dir).parent().unwrap().to_path_buf();
            std::fs::create_dir_all(blocked.parent().unwrap()).unwrap();
            std::fs::write(blocked, "a file where the exam folder belongs").unwrap();
        },
        |_opts| {},
    );
    let own = start_exam(&base, "start");
    let failed = poll_until(&base, EXAM_DESK, |b| b["error"].is_string());
    assert_generation_desk(
        "failed",
        &failed,
        GenerationAfter::Failed,
        &own,
        &serde_json::Value::Null,
    );
    assert!(
        failed["error"]
            .as_str()
            .is_some_and(|error| error.starts_with("keeping the exam for the other device")),
        "failed: the error names the keep: {failed}"
    );
    assert!(
        exam_file(guard.dir()).parent().unwrap().is_file(),
        "failed: no exam file was written"
    );
}

#[test]
fn the_poll_never_carries_a_question_or_a_key_point() {
    let _lock = exec_lock();
    for state in [
        GenerationState::Generating,
        GenerationState::Failed,
        GenerationState::Ready,
    ] {
        let cell = format!("{state:?}");
        let model = ExamModel::new();
        let (base, _guard) = exam_desk_server(&model);
        drive_generation_desk(&base, &model, state, &cell);
        let poll = http(&base, "GET", EXAM_DESK, &[], &[]);
        model.release();
        settled_generation(&base);
        let text = String::from_utf8_lossy(&poll.body).to_string();
        assert_eq!(200, poll.status, "{cell}: status");
        for absent in ["\"questions\"", EXAM_PROMPT, EXAM_POINT] {
            assert!(
                !text.contains(absent),
                "{cell}: the poll holds no {absent}: {text}"
            );
        }
    }
}

#[test]
fn remote_exam_start_refuses_each_deck_with_no_exam_with_409() {
    let (base, _guard) = spawn_full_server(None);

    for deck in ["sample.md", "trace.md"] {
        let resp = post_json(
            &base,
            "/api/remote/exam/start",
            &serde_json::json!({ "deck": deck }).to_string(),
        );
        assert_eq!(409, resp.status, "{deck}");
        assert!(resp.body.is_empty(), "{deck}: body: {:?}", resp.body);
    }
}

#[test]
fn remote_endpoints_require_the_token_like_the_rest_of_the_api() {
    let (base, _guard) = spawn_test_server_with("secret");

    let resp = http_without_token(
        &base,
        "POST",
        "/api/remote/ask",
        &[("Content-Type", "application/json")],
        b"not json",
    );
    assert_eq!(401, resp.status);
    assert!(resp.body.is_empty(), "body: {:?}", resp.body);

    let resp = http(
        &base,
        "POST",
        "/api/remote/ask",
        &[
            ("Content-Type", "application/json"),
            ("Authorization", "Bearer secret"),
        ],
        b"not json",
    );
    assert_ne!(401, resp.status, "body: {:?}", resp.body);

    let resp = http_without_token(
        &base,
        "POST",
        "/api/remote/ask/note",
        &[("Content-Type", "application/json")],
        b"not json",
    );
    assert_eq!(401, resp.status);
    assert!(resp.body.is_empty(), "body: {:?}", resp.body);

    let resp = http(
        &base,
        "POST",
        "/api/remote/ask/note",
        &[
            ("Content-Type", "application/json"),
            ("Authorization", "Bearer secret"),
        ],
        b"not json",
    );
    assert_ne!(401, resp.status, "body: {:?}", resp.body);

    let resp = http_without_token(
        &base,
        "POST",
        "/api/remote/generate",
        &[("Content-Type", "application/json")],
        b"not json",
    );
    assert_eq!(401, resp.status);
    assert!(resp.body.is_empty(), "body: {:?}", resp.body);

    let resp = http(
        &base,
        "POST",
        "/api/remote/generate",
        &[
            ("Content-Type", "application/json"),
            ("Authorization", "Bearer secret"),
        ],
        b"not json",
    );
    assert_ne!(401, resp.status, "body: {:?}", resp.body);

    for (method, path) in [
        ("POST", "/api/remote/exam/start"),
        ("GET", "/api/remote/exam"),
        ("GET", "/api/remote/exam/carried?sitting=sitting-one"),
        ("POST", "/api/remote/exam/close"),
        ("POST", "/api/remote/exam/grading"),
        ("GET", "/api/remote/exam/grading"),
        ("POST", "/api/remote/exam/grading/remediate"),
        ("POST", "/api/remote/exam/grading/close"),
    ] {
        let resp = http_without_token(
            &base,
            method,
            path,
            &[("Content-Type", "application/json")],
            b"not json",
        );
        assert_eq!(
            401, resp.status,
            "{method} {path} without the token: status {}",
            resp.status
        );
        assert!(
            resp.body.is_empty(),
            "{method} {path} without the token: body {:?}",
            resp.body
        );
        let resp = http(
            &base,
            method,
            path,
            &[
                ("Content-Type", "application/json"),
                ("Authorization", "Bearer secret"),
            ],
            b"not json",
        );
        assert_ne!(
            401, resp.status,
            "{method} {path} with the token: status {}",
            resp.status
        );
    }
}

/// Recursively reads every regular file under `dir` into a byte-keyed map
/// (path relative to `dir` → contents): a whole-tree byte snapshot for
/// asserting a remote endpoint placed no file anywhere in the decks dir, the
/// other half of THE IRON RULE alongside the store-file diff below.
fn snapshot_dir(dir: &Path) -> HashMap<PathBuf, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut HashMap<PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let rel = path.strip_prefix(root).unwrap().to_path_buf();
                out.insert(rel, std::fs::read(&path).unwrap());
            }
        }
    }
    let mut out = HashMap::new();
    walk(dir, dir, &mut out);
    out
}

/// THE IRON RULE, pinned: nothing under `/api/remote/*` ever writes the
/// server's own store OR places a file into its decks dir. A paired phone
/// owns its mastery/progress/cards (and, for generation, its own
/// destination), and the desktop only computes answers for it. Runs a remote
/// exam's generation, hand-off and close, a grade and remediation on the
/// grading desk, a tutor ask+draft+note round trip, and a full remote deck
/// generation against ONE server, then diffs the store file's bytes AND a
/// whole-tree snapshot of the decks dir before and after: a grade must not
/// mark the deck mastered, a remediation must not save the cards it returns,
/// a generation must not save the deck it returns: any of those would
/// show up here as changed bytes or a new file. The bounded writes are
/// asserted where they happen: a ready exam's file, gone again at its close,
/// and the sidecar a card create appends.
#[test]
fn remote_endpoints_never_write_the_server_store() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let grades_path = scripts.path().join("grades");
    std::fs::write(
        &grades_path,
        r#"{"grades":[{"verdict":"pass","feedback":"ok","missed":[]}]}"#,
    )
    .unwrap();
    let fake = branching_exam_cli(scripts.path(), &grades_path);
    let (base, guard) = spawn_full_server_fixture(Some(&fake), write_exam_deck_fixture, |_opts| {});
    let fixture_state = private_state_root(guard.dir());
    let _ = sync_root_id(&base);
    let before = snapshot_dir(&fixture_state);
    let decks_before = snapshot_dir(guard.dir());

    // (a) a remote exam generated, handed over, and closed.
    let started = post_json(
        &base,
        "/api/remote/exam/start",
        r#"{"deck":"examws/examdeck.md"}"#,
    );
    let started: serde_json::Value = serde_json::from_slice(&started.body).unwrap();
    let sitting = started["sitting"].as_str().unwrap_or_default().to_string();
    poll_until(&base, "/api/remote/exam", |b| b["phase"] == "ready");
    let kept = exam_file(guard.dir());
    let mut decks_open = snapshot_dir(guard.dir());
    assert!(
        decks_open
            .remove(kept.strip_prefix(guard.dir()).unwrap())
            .is_some(),
        "(a) a ready remote exam is kept in its file until its close"
    );
    assert_eq!(
        decks_before, decks_open,
        "(a) a ready remote exam writes no file but its exam file"
    );
    let kept_at_ready = std::fs::read(&kept).unwrap();
    let carried = carried_of(&base, &sitting);
    assert_eq!(200, carried.status, "(a) the exam is handed over");
    assert_eq!(
        kept_at_ready,
        std::fs::read(&kept).unwrap(),
        "(a) the hand-off writes nothing into the exam file"
    );
    assert_eq!(200, close_exam(&base, &sitting).status, "(a) close");
    assert!(!kept.exists(), "(a) the close removes the exam file");
    assert_eq!(
        decks_before,
        snapshot_dir(guard.dir()),
        "(a) a closed remote exam leaves no file behind"
    );

    // (b) a grade and a remediation on the grading desk.
    std::fs::write(
        &grades_path,
        r#"{"grades":[{"verdict":"fail","feedback":"no","missed":["gap one"]}]}"#,
    )
    .unwrap();
    let grade = post_json(
        &base,
        GRADING,
        &grade_body(&sitting, "examws/examdeck.md", "a1"),
    );
    assert_eq!(200, grade.status, "(b) grade");
    let graded = settled_grading(&base);
    assert_eq!("results", graded["phase"], "(b) graded: {graded}");
    let remediate = post_json(
        &base,
        GRADING_REMEDIATE,
        &remediation_body(&sitting, "examws/examdeck.md", "gap one"),
    );
    assert_eq!(200, remediate.status, "(b) remediate");
    let remediated = settled_grading(&base);
    assert_eq!(
        "remediated", remediated["phase"],
        "(b) remediated: {remediated}"
    );
    assert_eq!(
        decks_before,
        snapshot_dir(guard.dir()),
        "(b) a graded and remediated remote exam writes no file"
    );
    post_json(
        &base,
        GRADING_CLOSE,
        &serde_json::json!({ "sitting": sitting }).to_string(),
    );

    // (c) a tutor ask + draft round trip.
    post_json(
        &base,
        "/api/remote/ask",
        r#"{"card":{"deck_id":"deck-d1","card_id":"card-q1","subject":"examdeck.md","front":"c","back":["a"],"at":null},
            "history":[],"question":"why?"}"#,
    );
    let body = poll_until(&base, "/api/remote/ask", |b| {
        !b["thinking"].as_bool().unwrap()
    });
    assert!(body["error"].is_null(), "body: {body}");
    post_json(
        &base,
        "/api/remote/ask/draft",
        r#"{"card":{"deck_id":"deck-d1","card_id":"card-q1","subject":"examdeck.md","front":"c","back":["a"],"at":null},
            "history":[{"q":"why?","a":"because"}]}"#,
    );
    let body = poll_until(&base, "/api/remote/ask", |b| {
        !b["thinking"].as_bool().unwrap()
    });
    assert!(body["draft"].is_object(), "body: {body}");
    post_json(
        &base,
        "/api/remote/ask/note",
        r#"{"card":{"deck_id":"deck-d1","card_id":"card-q1","subject":"examdeck.md","front":"c","back":["a"],"at":null},
            "history":[{"q":"why?","a":"because"}]}"#,
    );
    let body = poll_until(&base, "/api/remote/ask", |b| {
        !b["thinking"].as_bool().unwrap()
    });
    assert!(body["note"].is_array(), "body: {body}");

    // (f) a full remote deck generation.
    post_json(
        &base,
        "/api/remote/generate",
        r#"{"url":"https://example.org"}"#,
    );
    let body = poll_until(&base, "/api/remote/generate", |b| {
        b["phase"] != "generating"
    });
    assert_eq!("done", body["phase"], "body: {body}");
    post_json(&base, "/api/remote/generate/close", "{}");

    let after = snapshot_dir(&fixture_state);
    assert_eq!(
        before, after,
        "no /api/remote/* call may write the server's own store"
    );
    let decks_after = snapshot_dir(guard.dir());
    assert_eq!(
        decks_before, decks_after,
        "no card-only /api/remote/* call may place a file into the server's decks dir; a resolved remote note's sidecar append is the one exception, covered by its own law"
    );

    // (g) a remote card create on a served deck: the other bounded write.
    let response = post_json(
        &base,
        "/api/remote/ask/card",
        r#"{"deck_id":"deck-examdeck","card_id":"card-e1","front":"term?","back":["definition"]}"#,
    );
    assert_eq!(200, response.status, "body: {:?}", response.body);
    assert_eq!(
        before,
        snapshot_dir(&fixture_state),
        "a remote card create never writes the server's own store"
    );
    let sidecar = alix::personal::sidecar_path(&guard.dir().join("examws/decks/examdeck.md"));
    let mut decks_now = snapshot_dir(guard.dir());
    assert!(
        decks_now
            .remove(sidecar.strip_prefix(guard.dir()).unwrap())
            .is_some(),
        "the create appended the served deck's sidecar"
    );
    assert_eq!(
        decks_before, decks_now,
        "a remote card create touches no file but that sidecar"
    );
}

/// Sends one keep-alive HTTP/1.1 GET (no `Connection: close`, so the socket
/// stays open after the reply, exactly like a browser's parallel sockets) and
/// reads the status line, headers, and `Content-Length` body back. Returns the
/// status code, or an error string if the bounded read times out.
fn keep_alive_get(base: &str, path: &str, timeout: Duration) -> Result<u16, String> {
    let host = base.strip_prefix("http://").ok_or("base is http://")?;
    let mut stream = TcpStream::connect(host).map_err(|e| format!("connect: {e}"))?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|e| format!("set_read_timeout: {e}"))?;
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {TEST_TOKEN}\r\n\r\n"
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("write: {e}"))?;

    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    loop {
        if let Some(head_end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..head_end]);
            let status = head
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|c| c.parse::<u16>().ok())
                .ok_or("no status line")?;
            let len: usize = head
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.trim()
                        .eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse().ok())?
                })
                .unwrap_or(0);
            if buf.len() >= head_end + 4 + len {
                return Ok(status);
            }
        }
        match stream.read(&mut chunk) {
            Ok(0) => return Err("eof before full response".to_string()),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) => return Err(format!("read: {e}")),
        }
    }
}

/// Regression for the keep-alive starvation bug: several browser-style parallel
/// keep-alive sockets must not wedge the server. Pre-worker-pool (a single
/// `recv()` consumer) this batch stalls far past the bound; the worker pool
/// serves every one promptly. The 10s bound is generous so CI never flakes.
#[test]
fn parallel_keep_alive_requests_all_complete_promptly() {
    let (base, _guard) = spawn_test_server();
    let endpoints = [
        "/api/version",
        "/api/keys",
        "/api/decks",
        "/api/state",
        "/api/pair",
        "/api/browse-keys",
        "/api/picker-keys",
        "/api/ask-info",
    ];
    // All sockets fire at the same instant, so the connections really are
    // in flight together rather than one-after-another.
    let barrier = Arc::new(std::sync::Barrier::new(endpoints.len()));
    let start = Instant::now();
    let handles: Vec<_> = endpoints
        .iter()
        .map(|&ep| {
            let base = base.clone();
            let barrier = Arc::clone(&barrier);
            thread::spawn(move || {
                barrier.wait();
                keep_alive_get(&base, ep, Duration::from_secs(10))
            })
        })
        .collect();
    for (ep, h) in endpoints.iter().zip(handles) {
        let res = h.join().expect("keep-alive request thread panicked");
        assert!(
            matches!(res, Ok(200)),
            "endpoint {ep} did not return 200 promptly: {res:?}"
        );
    }
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "parallel keep-alive requests wedged: took {:?}",
        start.elapsed()
    );
}

#[test]
fn a_burst_of_connections_to_a_fresh_server_is_answered_within_two_seconds() {
    const ROUNDS: usize = 5;
    const CONNECTIONS: usize = 8;
    for round in 0..ROUNDS {
        let (base, _guard) = spawn_test_server();
        let host = base.strip_prefix("http://").unwrap().to_string();
        let start = Arc::new(Barrier::new(CONNECTIONS));
        let clients: Vec<_> = (0..CONNECTIONS)
            .map(|n| {
                let start = Arc::clone(&start);
                let host = host.clone();
                thread::spawn(move || {
                    let mut stream = TcpStream::connect(&host).unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(2)))
                        .unwrap();
                    start.wait();
                    stream
                        .write_all(
                            format!(
                                "GET /api/version HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {TEST_TOKEN}\r\n\r\n"
                            )
                            .as_bytes(),
                        )
                        .unwrap();
                    let mut first = [0u8; 12];
                    let answered =
                        stream.read_exact(&mut first).is_ok() && &first == b"HTTP/1.1 200";
                    (n, answered, stream)
                })
            })
            .collect();
        let results: Vec<_> = clients
            .into_iter()
            .map(|client| client.join().unwrap())
            .collect();
        let unanswered: Vec<_> = results
            .iter()
            .filter(|(_, answered, _)| !answered)
            .map(|(n, _, _)| *n)
            .collect();
        assert!(
            unanswered.is_empty(),
            "round {round}: connections {unanswered:?} of {CONNECTIONS} got no reply within 2s"
        );
    }
}

#[test]
fn slow_idle_connections_do_not_prevent_a_fresh_request() {
    const CONNECTIONS: usize = 32;
    let (base, _guard) = spawn_test_server();
    let host = base.strip_prefix("http://").unwrap();
    let mut idle = Vec::new();
    for _ in 0..CONNECTIONS {
        let mut stream = TcpStream::connect(host).unwrap();
        stream.write_all(b"G").unwrap();
        idle.push(stream);
    }

    assert_eq!(
        Ok(200),
        keep_alive_get(&base, "/api/version", Duration::from_secs(2)),
        "a request stalled behind {CONNECTIONS} incomplete idle requests"
    );
}

/// The web "Add deck…" flow must stop a provider that produces nothing, at the
/// `[generate] idle_timeout_secs` inactivity limit rather than only at the
/// (one-hour by default) absolute limit.
#[test]
fn web_generate_stops_a_wedged_provider_at_the_inactivity_limit() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let fake = scripts.path().join("wedged-claude");
    std::fs::write(
        &fake,
        "#!/bin/sh\nPATH=/usr/bin:/bin\ncat >/dev/null\nexec sleep 600\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

    let (base, _guard) = spawn_full_server_fixture(
        Some(&fake),
        |_dir| {},
        |opts| {
            opts.generate.timeout_secs = 3;
            opts.generate.idle_timeout_secs = 1;
        },
    );

    let resp = post_json(
        &base,
        "/api/generate",
        r#"{"url":"https://example.org/article"}"#,
    );
    assert_eq!(200, resp.status);

    let body = poll_until(&base, "/api/generate", |b| b["phase"] != "generating");
    let error = body["error"].as_str().unwrap_or_default().to_string();
    assert!(
        error.contains("made no progress"),
        "the serve generate path must honour the inactivity limit: {error}"
    );
}

/// Saving a tutor note writes the deck file underneath a live session. The
/// card the learner was studying must still be the card they return to: the
/// web client keeps its client-side reveal position across the tutor close
/// (`closeAsk` assigns state without `apply`), which is only sound while the
/// card cannot change with the panel open.
#[test]
fn a_tutor_note_leaves_the_learner_on_the_same_card() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let fake = scripts.path().join("fake-tutor");
    std::fs::write(
        &fake,
        "#!/bin/sh\nPATH=/usr/bin:/bin\ncat >/dev/null\nprintf '%s\\n' 'a tutor answer'\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (base, guard) = spawn_full_server(Some(&fake));
    post_json(&base, "/api/select", r#"{"deck":"choice-armed.md"}"#);

    // The reported sequence answers the card first, so the client sits in its
    // feedback state with the tutor opened over it.
    let resp = post_choice(&base, 0);
    assert_eq!(200, resp.status, "answering the multiple-choice card");
    let resp = http(&base, "GET", "/api/state", &[], &[]);
    let graded: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    let studied = graded["card"]["front"].as_str().unwrap().to_string();

    let resp = post_gated(&base, "/api/ask", r#"{"question":"why?"}"#);
    assert_eq!(200, resp.status, "opening the tutor");
    poll_until(&base, "/api/ask", |b| b["thinking"] == false);

    let resp = post_gated(&base, "/api/ask/note", "{}");
    assert_eq!(200, resp.status, "saving the note");
    poll_until(&base, "/api/ask", |b| b["thinking"] == false);

    let resp = http(&base, "GET", "/api/state", &[], &[]);
    let after: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(
        studied,
        after["card"]["front"].as_str().unwrap_or_default(),
        "the learner returned to a different card after saving a tutor note; \
         deck on disk:\n{}",
        std::fs::read_to_string(guard.dir().join("sample.md")).unwrap_or_default()
    );
}

/// Every shape example must still PRODUCE the shape it advertises. Doctor
/// proves the file parses and a screenshot proves it rendered once; neither
/// proves the claim the example exists to make, and that claim is what an
/// author acts on. One row of `docs/include/deck-authoring-guide.md`, one assertion.
#[test]
fn every_shape_example_produces_the_shape_it_advertises() {
    let shapes = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/examples/shapes");
    let examined = std::cell::RefCell::new(Vec::new());
    let state_of = |deck: &str, depth: &str| -> serde_json::Value {
        examined.borrow_mut().push(deck.to_owned());
        let source = shapes.join(deck);
        let text = std::fs::read_to_string(&source)
            .unwrap_or_else(|error| panic!("missing shape example {}: {error}", source.display()));
        let (base, _guard) = spawn_full_server_fixture(
            None,
            |dir| std::fs::write(dir.join(deck), &text).unwrap(),
            |_opts| {},
        );
        let resp = post_json(
            &base,
            "/api/select",
            &format!(r#"{{"deck":"{deck}","depth":"{depth}"}}"#),
        );
        let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!("review", body["phase"], "{deck}: {body}");
        body
    };

    // A table row's Recognize options come from its own column, with no AI
    // cache in this fixture, which is the whole reason the shape earns a row.
    let table = state_of("table.md", "recognize");
    let options = table["choices"]
        .as_array()
        .unwrap_or_else(|| panic!("table.md must sample its own column: {table}"));
    assert!(options.len() >= 2, "table.md: {table}");

    // Ordered steps: the answer uncovers one line at a time, and Reconstruct
    // grades them in order.
    let line = state_of("reveal-line.md", "reconstruct");
    assert_eq!("typeline", line["mode"], "reveal-line.md: {line}");

    // An answer that cannot be typed.
    let draw = state_of("draw.md", "recall");
    assert_eq!("draw", draw["input"], "draw.md: {draw}");

    // Cloze: the card id carries a span-stamp suffix, one sub-card per blank.
    let cloze = state_of("cloze.md", "recall");
    let id = cloze["card"]["id"].as_str().unwrap_or_default();
    assert!(
        id.rsplit('-')
            .next()
            .is_some_and(|tail| tail.len() == 7 && tail.starts_with('b')),
        "cloze.md must serve a span sub-card, got {id}"
    );

    // Authored options need no augmentation to render as a pick.
    let choices = state_of("authored-choices.md", "recognize");
    assert_eq!("choice", choices["mode"], "authored-choices.md: {choices}");

    // Both directions from one authoring act: the reversed half is its own
    // card, marked by the `-r` suffix.
    let both = state_of("direction-both.md", "recall");
    assert_eq!(
        4, both["initial"],
        "direction-both.md: two authored cards must yield four: {both}"
    );

    // The default, and not a failure.
    let plain = state_of("plain.md", "recall");
    assert_eq!("flip", plain["mode"], "plain.md: {plain}");

    // Each shape asserts a different property, so this cannot be a sweep.
    // Compare what was examined against the directory instead: a shape
    // example added without its own law above fails here rather than
    // shipping unheld.
    let mut examined = examined.into_inner();
    examined.sort();
    let mut present = std::fs::read_dir(&shapes)
        .expect("docs/examples/shapes is readable")
        .map(|entry| entry.expect("unreadable entry").file_name())
        .filter_map(|name| name.to_str().map(str::to_owned))
        .filter(|name| name.ends_with(".md"))
        .collect::<Vec<_>>();
    present.sort();
    assert_eq!(
        present, examined,
        "every shape example needs a law of its own here"
    );
}

/// T3 acceptance for {#personal-sidecar}: a tutor note leaves the authored deck
/// byte-identical and lands in the sidecar instead. Hashing the whole file is
/// the sharp form — an appended `>` line, a rewritten front, or a re-stamped id
/// The server's half of the cross-client parity law. Its pair lives in the
/// mobile bridge and asserts `alix_test_support::after_note()` too; the two cannot
/// share a binary, since the bridge builds the lean core and the server needs
/// `full`. A route that stops agreeing turns one of them red.
#[test]
fn taking_a_tutor_note_leaves_the_effects_every_client_must_leave() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let fake = fake_reply(scripts.path(), alix_test_support::NOTE);
    let (base, guard) = spawn_full_server_fixture(
        Some(&fake),
        |dir| {
            alix_test_support::seed(dir);
        },
        |_opts| {},
    );
    let deck = guard.dir().join(alix_test_support::DECK_FILE);

    post_json(
        &base,
        "/api/select",
        &format!(
            r#"{{"deck":"{}","depth":"recall"}}"#,
            alix_test_support::DECK_FILE
        ),
    );
    post_gated(
        &base,
        "/api/ask",
        r#"{"question":"why is that the answer?"}"#,
    );
    poll_until(&base, "/api/ask", |b| b["thinking"] == false);
    post_gated(&base, "/api/ask/note", "{}");
    poll_until(&base, "/api/ask", |b| b["thinking"] == false);

    assert_eq!(
        alix_test_support::after_note(),
        alix_test_support::capture(&deck, &state_root(guard.dir())),
        "the server must leave exactly the effects the bridge leaves"
    );
}

/// Server half of the grade row. Pair:
/// `passing_a_card_leaves_the_effects_every_client_must_leave` in the bridge.
#[test]
fn passing_a_card_leaves_the_effects_every_client_must_leave() {
    let _lock = exec_lock();
    let (base, guard) = spawn_full_server_fixture(
        None,
        |dir| {
            alix_test_support::seed(dir);
        },
        |_opts| {},
    );
    let deck = guard.dir().join(alix_test_support::DECK_FILE);

    post_json(
        &base,
        "/api/select",
        &format!(
            r#"{{"deck":"{}","depth":"recall"}}"#,
            alix_test_support::DECK_FILE
        ),
    );
    let resp = post_gated(&base, "/api/grade", r#"{"grade":"passed"}"#);
    assert_eq!(200, resp.status, "{}", String::from_utf8_lossy(&resp.body));

    assert_eq!(
        alix_test_support::after_pass(),
        alix_test_support::capture(&deck, &state_root(guard.dir())),
        "the server must leave exactly the effects the bridge leaves"
    );
}

/// Server half of the mint row. Pair:
/// `minting_a_card_leaves_the_effects_every_client_must_leave` in the bridge.
#[test]
fn minting_a_card_leaves_the_effects_every_client_must_leave() {
    let _lock = exec_lock();
    let (base, guard) = spawn_full_server_fixture(
        None,
        |dir| {
            alix_test_support::seed(dir);
        },
        |_opts| {},
    );
    let deck = guard.dir().join(alix_test_support::DECK_FILE);

    post_json(
        &base,
        "/api/select",
        &format!(
            r#"{{"deck":"{}","depth":"recall"}}"#,
            alix_test_support::DECK_FILE
        ),
    );
    let resp = post_gated(
        &base,
        "/api/ask/card/create",
        &format!(
            r#"{{"front":"{}","back":["{}"]}}"#,
            alix_test_support::MINTED_FRONT,
            alix_test_support::MINTED_BACK
        ),
    );
    assert_eq!(200, resp.status, "{}", String::from_utf8_lossy(&resp.body));

    assert_eq!(
        alix_test_support::after_mint(),
        alix_test_support::capture(&deck, &state_root(guard.dir())),
        "the server must leave exactly the effects the bridge leaves"
    );
}

/// all fail it.
#[test]
fn a_tutor_note_leaves_the_authored_deck_untouched_and_writes_the_sidecar() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let fake = fake_reply(scripts.path(), "the condensed insight");
    let (base, guard) = spawn_full_server(Some(&fake));
    let deck = guard.dir().join("sample.md");
    let sidecar = guard.dir().join("sample.local.md");
    let before = std::fs::read(&deck).unwrap();

    post_json(
        &base,
        "/api/select",
        r#"{"deck":"sample.md","depth":"recall"}"#,
    );
    post_gated(
        &base,
        "/api/ask",
        r#"{"question":"why is that the answer?"}"#,
    );
    poll_until(&base, "/api/ask", |b| b["thinking"] == false);
    post_gated(&base, "/api/ask/note", "{}");
    poll_until(&base, "/api/ask", |b| b["thinking"] == false);

    assert_eq!(
        before,
        std::fs::read(&deck).unwrap(),
        "alix must never write the authored deck again"
    );
    let written = std::fs::read_to_string(&sidecar).expect("the note went to a sidecar");
    assert!(
        written.contains("the condensed insight"),
        "sidecar:\n{written}"
    );
    assert!(
        written.contains("for: deck-sample"),
        "the sidecar names its deck: {written}"
    );
    let block: Vec<&str> = written
        .lines()
        .skip_while(|line| *line != "<!-- note: card-s1 -->")
        .collect();
    assert_eq!(
        Some(&"<!-- note: card-s1 -->"),
        block.first(),
        "the machine line opens the block: {written}"
    );
    assert!(
        block[1..]
            .iter()
            .any(|line| line.contains("the condensed insight")),
        "the note it carries follows it: {written}"
    );
}

#[test]
fn a_sync_listing_failure_answers_with_its_message() {
    let (base, guard) = spawn_test_server_booted(|_| {});
    let version = http(&base, "GET", "/api/version", &[], &[]);
    assert_eq!(
        200, version.status,
        "the server is up before the root id is corrupted"
    );
    let sync_toml = guard.dir().join(".alix/sync.toml");
    std::fs::write(&sync_toml, "root_id = 5\n").unwrap();

    let entries = http(&base, "GET", "/api/sync/entries", &[], &[]);

    assert_eq!(500, entries.status);
    let body = String::from_utf8_lossy(&entries.body);
    assert!(
        body.contains("root_id must be a string"),
        "the failure names itself instead of an empty body: {body:?}"
    );
    drop(guard);
}

#[test]
fn one_unparseable_deck_is_left_out_without_disabling_healthy_sync_routes() {
    let (base, guard) = spawn_test_server_booted(|dir| {
        std::fs::write(
            dir.join("broken.md"),
            "---\nformat-version: 1\nid: deck-brok0000000000000000000a\n---\n## q\n",
        )
        .unwrap();
    });
    let version = http(&base, "GET", "/api/version", &[], &[]);
    assert_eq!(200, version.status, "the phone still pairs");

    let entries = http(&base, "GET", "/api/sync/entries", &[], &[]);
    assert_eq!(
        200,
        entries.status,
        "one unparseable deck must not disable the entries listing: body {:?}",
        String::from_utf8_lossy(&entries.body)
    );
    let entries_json: serde_json::Value = serde_json::from_slice(&entries.body).unwrap();
    let broken = entries_json["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == "broken.md")
        .unwrap();
    assert_eq!(0, broken["members"], "the rejected deck is not a member");
    assert_eq!(
        serde_json::json!(["broken.md"]),
        broken["left_out"],
        "the listing names the rejected entry-relative path"
    );
    let healthy = entries_json["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == "sample.md")
        .unwrap();
    assert_eq!(serde_json::json!([]), healthy["left_out"]);

    let pull = http(&base, "GET", "/api/sync/pull?entry=sample.md", &[], &[]);
    assert_eq!(200, pull.status, "the healthy entry must still pull");

    let root_id = sync_root_id(&base);
    let push = sync_push(
        &base,
        "deck-sample",
        &root_id,
        "none",
        &sync_document("deck-sample", "phone"),
    );
    assert_eq!(
        200, push.status,
        "the healthy deck must still accept a push"
    );
    let _ = guard;
}

#[test]
fn percent_encoded_space_and_unicode_names_resolve_for_pull_and_share() {
    let (base, _guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        for (name, deck_id, card_id) in [
            (
                "German Verbs.md",
                "deck-germ0000000000000000000a",
                "card-germ0000000000000000000a",
            ),
            (
                "日本語.md",
                "deck-japa0000000000000000000a",
                "card-japa0000000000000000000a",
            ),
        ] {
            std::fs::write(
                dir.join(name),
                format!(
                    "---\nformat-version: 1\nid: {deck_id}\n---\n## q\na\n<!-- id: {card_id} -->\n"
                ),
            )
            .unwrap();
        }
    });

    let entries = http(&base, "GET", "/api/sync/entries", &[], &[]);
    assert_eq!(200, entries.status);
    let listed: serde_json::Value = serde_json::from_slice(&entries.body).unwrap();
    for (name, encoded) in [
        ("German Verbs.md", "German%20Verbs.md"),
        ("日本語.md", "%E6%97%A5%E6%9C%AC%E8%AA%9E.md"),
    ] {
        assert!(
            listed["entries"]
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| entry["name"] == name),
            "entries advertises {name}: {listed}"
        );
        let pull = http(
            &base,
            "GET",
            &format!("/api/sync/pull?entry={encoded}"),
            &[],
            &[],
        );
        assert_eq!(200, pull.status, "pull resolves {name}");
        let share = http(
            &base,
            "GET",
            &format!("/api/share/zip?deck={encoded}"),
            &[],
            &[],
        );
        assert_eq!(200, share.status, "share resolves {name}");
    }
}

#[test]
fn law_a_plus_and_a_percent_twenty_both_decode_to_a_space() {
    let (base, _guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        std::fs::write(
            dir.join("German Verbs.md"),
            "---\nformat-version: 1\nid: deck-germ0000000000000000000a\n---\n## q\na\n<!-- id: card-germ0000000000000000000a -->\n",
        )
        .unwrap();
    });
    let root_id = sync_root_id(&base);
    let push_headers = [
        ("X-Alix-Root", root_id.as_str()),
        ("X-Alix-Pulled-Revision", "none"),
    ];
    let mut failures = Vec::new();
    for (label, method, template, headers, body) in [
        (
            "pull",
            "GET",
            "/api/sync/pull?entry=German{space}Verbs.md",
            &[][..],
            Vec::new(),
        ),
        (
            "share zip",
            "GET",
            "/api/share/zip?deck=German{space}Verbs.md",
            &[][..],
            Vec::new(),
        ),
        (
            "push",
            "POST",
            "/api/sync/push?deck={space}deck-germ0000000000000000000a",
            &push_headers[..],
            sync_document("deck-germ0000000000000000000a", "phone"),
        ),
    ] {
        let answers: Vec<(u16, Option<String>)> = ["%20", "+"]
            .iter()
            .map(|space| {
                let resp = http(
                    &base,
                    method,
                    &template.replace("{space}", space),
                    headers,
                    &body,
                );
                (
                    resp.status,
                    resp.header("Content-Length").map(str::to_string),
                )
            })
            .collect();
        let resolved = label != "push";
        if answers[0] != answers[1] || (answers[0].0 == 200) != resolved {
            failures.push(format!(
                "{label}: %20 answered {:?}, + answered {:?}",
                answers[0], answers[1]
            ));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

type MalformedQueryRow<'a> = (
    &'a str,
    &'a str,
    &'a str,
    &'a [(&'a str, &'a str)],
    &'a [u8],
    u16,
);

#[test]
fn law_a_malformed_query_answers_its_pinned_status() {
    let (base, _guard) = spawn_test_server();
    let root_id = sync_root_id(&base);
    let push_headers = [
        ("X-Alix-Root", root_id.as_str()),
        ("X-Alix-Pulled-Revision", "none"),
    ];
    let document = sync_document("deck-sample", "phone");
    let rows: Vec<MalformedQueryRow> = vec![
        (
            "pull, a bad escape",
            "GET",
            "/api/sync/pull?entry=%GG",
            &[],
            &[],
            400,
        ),
        (
            "pull, cut UTF-8",
            "GET",
            "/api/sync/pull?entry=%E6%97",
            &[],
            &[],
            400,
        ),
        (
            "pull, the key twice",
            "GET",
            "/api/sync/pull?entry=sample.md&entry=sample.md",
            &[],
            &[],
            400,
        ),
        (
            "push, a bad escape",
            "POST",
            "/api/sync/push?deck=%GG",
            &push_headers,
            &document,
            400,
        ),
        (
            "push, the key twice",
            "POST",
            "/api/sync/push?deck=deck-sample&deck=deck-sample",
            &push_headers,
            &document,
            400,
        ),
        (
            "share zip, a bad escape",
            "GET",
            "/api/share/zip?deck=%GG",
            &[],
            &[],
            400,
        ),
        (
            "share zip, the key twice",
            "GET",
            "/api/share/zip?deck=sample.md&deck=sample.md",
            &[],
            &[],
            400,
        ),
        (
            "receive zip, a bad escape",
            "POST",
            "/api/receive/zip?dest=%GG",
            &[],
            b"not a zip",
            400,
        ),
        (
            "carried exam, a bad escape",
            "GET",
            "/api/remote/exam/carried?sitting=%GG",
            &[],
            &[],
            404,
        ),
        (
            "carried exam, the key twice",
            "GET",
            "/api/remote/exam/carried?sitting=a&sitting=b",
            &[],
            &[],
            400,
        ),
    ];
    let mut failures = Vec::new();
    for (label, method, path, headers, body, expected) in rows {
        let status = http(&base, method, path, headers, body).status;
        if status != expected {
            failures.push(format!(
                "{label}: {method} {path} answered {status}, pinned {expected}"
            ));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

fn padded_pull_deck(pad: &str) -> String {
    format!(
        "---\nformat-version: 1\nid: \"deck-large\"\n---\n## pad\n{pad}\n<!-- id: card-pad -->\n"
    )
}

fn printable_noise(length: usize) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            ALPHABET[(state % ALPHABET.len() as u64) as usize] as char
        })
        .collect()
}

#[test]
fn every_pull_carries_its_content_length_whatever_its_size() {
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        std::fs::write(
            dir.join("above-32k.md"),
            padded_pull_deck(&printable_noise(50_000)),
        )
        .unwrap();
        std::fs::write(
            dir.join("above-1m.md"),
            padded_pull_deck(&printable_noise(1_500_000)),
        )
        .unwrap();
    });
    let mut failures = Vec::new();
    for (entry, above) in [
        ("sample.md", 0),
        ("above-32k.md", 32 * 1024),
        ("above-1m.md", 1024 * 1024),
    ] {
        let pull = http(
            &base,
            "GET",
            &format!("/api/sync/pull?entry={entry}"),
            &[],
            &[],
        );
        let received = pull.body.len();
        let observed = (
            pull.status,
            pull.header("Content-Length").map(str::to_string),
            pull.header("Transfer-Encoding").map(str::to_string),
            zip::ZipArchive::new(std::io::Cursor::new(&pull.body)).is_ok(),
            received > above,
        );
        if observed != (200, Some(received.to_string()), None, true, true) {
            failures.push(format!(
                "{entry}: {received} bytes received, (status, Content-Length, Transfer-Encoding, valid archive, above {above}) = {observed:?}"
            ));
        }
    }
    drop(guard);
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn law_opening_any_picker_session_ends_an_active_augment_session() {
    let openers = [
        ("select", "/api/select", r#"{"deck":"walk.md"}"#),
        ("browse", "/api/browse", r#"{"deck":"walk.md"}"#),
        ("walk", "/api/walk", r#"{"deck":"walk.md"}"#),
    ];
    for (name, route, body) in openers {
        let (base, _guard) = spawn_full_server_fixture(None, write_walk_deck, |_| {});
        assert_eq!(
            200,
            post_json(&base, "/api/augment/open", r#"{"deck":"sample.md"}"#).status,
            "{name}: the augment session opens"
        );
        assert_eq!(
            200,
            post_json(&base, route, body).status,
            "{name}: the session opens over it"
        );
        assert_eq!(
            409,
            http(&base, "GET", "/api/augment", &[], &[]).status,
            "{name}: opening it ends the augment session"
        );
    }
}

#[test]
fn an_opened_hint_turns_the_next_pass_into_partial_and_names_only_the_current_card() {
    let (base, _guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        std::fs::write(
            dir.join("hinted.md"),
            "---\nformat-version: 1\nid: \"deck-hinted\"\n---\n## Capital of France?\n> [!TIP]\n> A river city.\n\n---\nParis\n<!-- id: card-h1 -->\n",
        )
        .unwrap();
    });
    let selected = post_json(&base, "/api/select", r#"{"deck":"hinted.md"}"#);
    assert_eq!(200, selected.status, "select");
    let state = get_json(&base, "/api/state");
    assert_eq!(
        1,
        state["card"]["hints"].as_array().map_or(0, Vec::len),
        "state: {state}"
    );
    let card = state["card"]["id"].as_str().unwrap().to_string();
    let revision = state["study_revision"].as_u64().unwrap();
    let open = |card: &str, revision: u64| {
        http(
            &base,
            "POST",
            "/api/hint",
            &[
                ("Content-Type", "application/json"),
                ("X-Alix-Study-Revision", &revision.to_string()),
            ],
            serde_json::json!({ "card": card }).to_string().as_bytes(),
        )
        .status
    };

    assert_eq!(409, open("card-not-on-screen", revision), "another card");
    assert_eq!(409, open(&card, revision + 1), "a stale revision");
    assert_eq!(204, open(&card, revision), "the current card");

    let graded = post_gated(&base, "/api/grade", r#"{"grade":"passed"}"#);
    let body: serde_json::Value = serde_json::from_slice(&graded.body).unwrap();
    assert_eq!(
        (1, 1),
        (
            body["passed"].as_u64().unwrap(),
            body["partial"].as_u64().unwrap()
        ),
        "a pass after an opened hint records Partial: {body}"
    );
}

#[test]
fn a_tracked_launch_marks_the_graded_review_with_its_confidence_and_the_deck_remembers_tracking() {
    let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
        std::fs::write(
            dir.join("tracked.md"),
            "---\nformat-version: 1\nid: \"deck-tracked\"\n---\n## Capital of France?\nParis\n<!-- id: card-t1 -->\n",
        )
        .unwrap();
    });
    let mark = |card: &str, revision: u64, confidence: &str| {
        http(
            &base,
            "POST",
            "/api/confidence",
            &[
                ("Content-Type", "application/json"),
                ("X-Alix-Study-Revision", &revision.to_string()),
            ],
            serde_json::json!({ "card": card, "confidence": confidence })
                .to_string()
                .as_bytes(),
        )
        .status
    };

    assert_eq!(
        200,
        post_json(&base, "/api/select", r#"{"deck":"tracked.md"}"#).status,
        "untracked select"
    );
    let state = get_json(&base, "/api/state");
    assert_eq!(
        None,
        state.get("track_confidence"),
        "untracked state omits the flag: {state}"
    );
    let card = state["card"]["id"].as_str().unwrap().to_string();
    let revision = state["study_revision"].as_u64().unwrap();
    assert_eq!(
        409,
        mark(&card, revision, "sure"),
        "untracked: the mark is refused"
    );

    assert_eq!(
        200,
        post_json(
            &base,
            "/api/select",
            r#"{"deck":"tracked.md","track_confidence":true}"#
        )
        .status,
        "tracked select"
    );
    let state = get_json(&base, "/api/state");
    assert_eq!(
        Some(true),
        state["track_confidence"].as_bool(),
        "tracked state: {state}"
    );
    let card = state["card"]["id"].as_str().unwrap().to_string();
    let revision = state["study_revision"].as_u64().unwrap();
    assert_eq!(
        400,
        mark(&card, revision, "guessed"),
        "an unknown confidence value"
    );
    assert_eq!(
        409,
        mark("card-not-on-screen", revision, "sure"),
        "another card"
    );
    assert_eq!(409, mark(&card, revision + 1, "sure"), "a stale revision");
    assert_eq!(204, mark(&card, revision, "sure"), "the current card");
    assert_eq!(
        200,
        post_gated(&base, "/api/grade", r#"{"grade":"failed"}"#).status,
        "grade"
    );

    let progress =
        std::fs::read_to_string(guard.dir().join(".alix/progress/deck-tracked.json")).unwrap();
    let progress: serde_json::Value = serde_json::from_str(&progress).unwrap();
    assert_eq!(
        Some(true),
        progress["deck"]["track_confidence"].as_bool(),
        "toggle saved: {progress}"
    );
    let history = &progress["cards"]["card-t1"]["history"];
    assert_eq!(
        Some("sure"),
        history
            .as_array()
            .and_then(|h| h.last())
            .and_then(|r| r["confidence"].as_str()),
        "the graded review carries its mark: {progress}"
    );

    assert_eq!(
        200,
        post_json(&base, "/api/select", r#"{"deck":"tracked.md"}"#).status,
        "a later plain select"
    );
    assert_eq!(
        Some(true),
        get_json(&base, "/api/state")["track_confidence"].as_bool(),
        "a launch without the field keeps the stored toggle"
    );
}

const GRADING: &str = "/api/remote/exam/grading";
const GRADING_REMEDIATE: &str = "/api/remote/exam/grading/remediate";
const GRADING_CLOSE: &str = "/api/remote/exam/grading/close";
const GRADING_BODY_LIMIT: usize = 4 * 1024 * 1024;
const UNSERVED_DECK: &str = "elsewhere/unserved.md";

/// A fake model for the grading desk. Every call appends its arguments to
/// `calls.log`; while `hold` exists a call parks on the `gate` fifo, which
/// this value keeps open read-write so a release is never lost and an open
/// never blocks; while `fail` exists a call answers with text no grader
/// accepts. Grade calls answer with `grades`; any other call answers with
/// one card named after the first `gap-*` word of its prompt.
struct GradingModel {
    dir: TempDir,
    gate: std::fs::File,
    fake: PathBuf,
}

impl GradingModel {
    fn new(grades: &str) -> Self {
        let dir = TempDir::new().unwrap();
        let gate_path = dir.path().join("gate");
        mkfifo_at(&gate_path);
        let gate = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&gate_path)
            .expect("a fifo opens read-write without a reader");
        std::fs::write(dir.path().join("grades"), grades).unwrap();
        let fake = dir.path().join("fake-claude");
        let at = |name: &str| dir.path().join(name).display().to_string();
        std::fs::write(
            &fake,
            format!(
                "#!/bin/sh\nPATH=/usr/bin:/bin\ninput=$(cat)\n\
                 printf '%s\\n' \"$*\" >> {calls}\n\
                 if [ -e {hold} ]; then read _ < {gate}; fi\n\
                 if [ -e {fail} ]; then printf 'no grades here'; exit 0; fi\n\
                 case \"$input\" in\n\
                 *'\"grades\"'*) cat {grades} ;;\n\
                 *) printf '## %s?\\nanswer\\n' \"$(printf '%s\\n' \"$input\" | grep -o 'gap-[a-z]*' | head -n 1)\" ;;\n\
                 esac\n\
                 printf 'end\\n' >> {ended}\n",
                calls = at("calls.log"),
                hold = at("hold"),
                gate = gate_path.display(),
                fail = at("fail"),
                grades = at("grades"),
                ended = at("ended.log"),
            ),
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        Self { dir, gate, fake }
    }

    fn switch(&self, name: &str, on: bool) {
        let path = self.dir.path().join(name);
        if on {
            std::fs::write(path, "").unwrap();
        } else if path.exists() {
            std::fs::remove_file(path).unwrap();
        }
    }

    fn hold(&self, on: bool) {
        self.switch("hold", on);
    }

    fn fail(&self, on: bool) {
        self.switch("fail", on);
    }

    fn release(&self) {
        let _ = (&self.gate).write_all(b"go\ngo\n");
    }

    fn release_one(&self) {
        let _ = (&self.gate).write_all(b"go\n");
    }

    fn lines(&self, name: &str) -> Vec<String> {
        std::fs::read_to_string(self.dir.path().join(name))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn calls(&self) -> usize {
        self.lines("calls.log").len()
    }
}

impl Drop for GradingModel {
    fn drop(&mut self) {
        self.release();
    }
}

fn grade_body(sitting: &str, deck: &str, answer: &str) -> String {
    serde_json::json!({
        "version": 1,
        "sitting": sitting,
        "deck": deck,
        "strictness": "balanced",
        "full": true,
        "questions": [{"topic": 0, "prompt": "Q1", "points": ["p1"]}],
        "answers": [answer],
    })
    .to_string()
}

fn remediation_body(sitting: &str, deck: &str, gap: &str) -> String {
    serde_json::json!({
        "sitting": sitting,
        "deck": deck,
        "topics": [{"topic": 0, "gaps": [gap]}],
    })
    .to_string()
}

fn padded_to(body: &str, length: usize) -> Vec<u8> {
    let mut bytes = body.as_bytes().to_vec();
    assert!(bytes.len() <= length, "the body fits before padding");
    bytes.resize(length, b' ');
    bytes
}

fn post_bytes(base: &str, path: &str, body: &[u8]) -> HttpResp {
    http(
        base,
        "POST",
        path,
        &[("Content-Type", "application/json")],
        body,
    )
}

fn settled_grading(base: &str) -> serde_json::Value {
    poll_until(base, GRADING, |b| b["thinking"] == false)
}

fn grading_server(model: &GradingModel) -> (String, Guard) {
    spawn_full_server_fixture(Some(&model.fake), |_| {}, |_| {})
}

#[derive(Clone, Copy, Debug)]
enum DeskState {
    Idle,
    Running,
    Done,
    Failed,
}

#[derive(Clone, Copy, Debug)]
enum DeskRow {
    GradeEqual,
    GradeDifferent,
    RemediateEqual,
    RemediateDifferent,
    Poll,
    CloseOwn,
    CloseOther,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum DeskAfter {
    Idle,
    Running(&'static str),
    Done(&'static str),
    Failed(&'static str),
}

const DESK_SITTING: &str = "sitting-one";

fn first_request(remediation: bool) -> (&'static str, String) {
    if remediation {
        (
            GRADING_REMEDIATE,
            remediation_body(DESK_SITTING, UNSERVED_DECK, "gap-one"),
        )
    } else {
        (
            GRADING,
            grade_body(DESK_SITTING, UNSERVED_DECK, "first answer"),
        )
    }
}

fn second_request(remediation: bool) -> (&'static str, String) {
    if remediation {
        (
            GRADING_REMEDIATE,
            remediation_body(DESK_SITTING, UNSERVED_DECK, "gap-two"),
        )
    } else {
        (
            GRADING,
            grade_body(DESK_SITTING, UNSERVED_DECK, "second answer"),
        )
    }
}

fn drive_desk(base: &str, model: &GradingModel, state: DeskState, remediation: bool, cell: &str) {
    let (path, body) = first_request(remediation);
    match state {
        DeskState::Idle => {}
        DeskState::Running => {
            model.hold(true);
            let status = post_json(base, path, &body).status;
            assert_eq!(200, status, "{cell}: setup start, status {status}");
            poll_until(base, "/api/version", |_| model.calls() == 1);
        }
        DeskState::Done => {
            let status = post_json(base, path, &body).status;
            assert_eq!(200, status, "{cell}: setup start, status {status}");
            let done = settled_grading(base);
            assert!(
                done["error"].is_null(),
                "{cell}: setup ends without an error: {done}"
            );
        }
        DeskState::Failed => {
            model.fail(true);
            let status = post_json(base, path, &body).status;
            assert_eq!(200, status, "{cell}: setup start, status {status}");
            let failed = settled_grading(base);
            assert!(
                failed["error"].is_string(),
                "{cell}: setup ends with an error: {failed}"
            );
            model.fail(false);
        }
    }
}

fn reply_of(resp: &HttpResp) -> Option<serde_json::Value> {
    (resp.status == 200).then(|| serde_json::from_slice(&resp.body).unwrap_or_default())
}

fn send_row(base: &str, row: DeskRow) -> (u16, Option<serde_json::Value>) {
    let send = |(path, body): (&str, String)| {
        let resp = post_json(base, path, &body);
        (resp.status, reply_of(&resp))
    };
    match row {
        DeskRow::GradeEqual => send(first_request(false)),
        DeskRow::GradeDifferent => send(second_request(false)),
        DeskRow::RemediateEqual => send(first_request(true)),
        DeskRow::RemediateDifferent => send(second_request(true)),
        DeskRow::Poll => (http(base, "GET", GRADING, &[], &[]).status, None),
        DeskRow::CloseOwn => (
            post_json(
                base,
                GRADING_CLOSE,
                &serde_json::json!({ "sitting": DESK_SITTING }).to_string(),
            )
            .status,
            None,
        ),
        DeskRow::CloseOther => (
            post_json(base, GRADING_CLOSE, r#"{"sitting":"sitting-two"}"#).status,
            None,
        ),
    }
}

fn assert_desk(cell: &str, poll: &serde_json::Value, after: DeskAfter) {
    let (phase, sitting, thinking, error) = match after {
        DeskAfter::Idle => ("idle", None, false, false),
        DeskAfter::Running(phase) => (phase, Some(DESK_SITTING), true, false),
        DeskAfter::Done(phase) => (phase, Some(DESK_SITTING), false, false),
        DeskAfter::Failed(phase) => (phase, Some(DESK_SITTING), false, true),
    };
    assert_eq!(phase, poll["phase"], "{cell}: phase: {poll}");
    assert_eq!(
        sitting.map_or(serde_json::Value::Null, serde_json::Value::from),
        poll["sitting"],
        "{cell}: sitting: {poll}"
    );
    assert_eq!(thinking, poll["thinking"], "{cell}: thinking: {poll}");
    assert_eq!(error, poll["error"].is_string(), "{cell}: error: {poll}");
}

#[test]
fn the_grading_desk_answers_every_request_in_every_state_as_tabled() {
    use DeskAfter::{Done, Failed, Idle as NowIdle, Running};
    use DeskRow::*;
    use DeskState::{Done as WasDone, Failed as WasFailed, Idle as WasIdle, Running as WasRunning};
    let _lock = exec_lock();
    let grades = r#"{"grades":[{"verdict":"fail","feedback":"no","missed":["gap-one"]}]}"#;
    let table: [(DeskRow, DeskState, u16, DeskAfter, usize); 26] = [
        (GradeDifferent, WasIdle, 200, Running("grading"), 1),
        (RemediateDifferent, WasIdle, 200, Running("remediating"), 1),
        (Poll, WasIdle, 200, NowIdle, 0),
        (CloseOwn, WasIdle, 200, NowIdle, 0),
        (CloseOther, WasIdle, 200, NowIdle, 0),
        (GradeEqual, WasRunning, 200, Running("grading"), 1),
        (GradeDifferent, WasRunning, 409, Running("grading"), 1),
        (RemediateEqual, WasRunning, 200, Running("remediating"), 1),
        (
            RemediateDifferent,
            WasRunning,
            409,
            Running("remediating"),
            1,
        ),
        (Poll, WasRunning, 200, Running("grading"), 1),
        (CloseOwn, WasRunning, 200, NowIdle, 1),
        (CloseOther, WasRunning, 200, Running("grading"), 1),
        (GradeEqual, WasDone, 200, Done("results"), 1),
        (GradeDifferent, WasDone, 200, Running("grading"), 2),
        (RemediateEqual, WasDone, 200, Done("remediated"), 1),
        (RemediateDifferent, WasDone, 200, Running("remediating"), 2),
        (Poll, WasDone, 200, Done("results"), 1),
        (CloseOwn, WasDone, 200, NowIdle, 1),
        (CloseOther, WasDone, 200, Done("results"), 1),
        (GradeEqual, WasFailed, 200, Running("grading"), 2),
        (GradeDifferent, WasFailed, 200, Running("grading"), 2),
        (RemediateEqual, WasFailed, 200, Running("remediating"), 2),
        (
            RemediateDifferent,
            WasFailed,
            200,
            Running("remediating"),
            2,
        ),
        (Poll, WasFailed, 200, Failed("grading"), 1),
        (CloseOwn, WasFailed, 200, NowIdle, 1),
        (CloseOther, WasFailed, 200, Failed("grading"), 1),
    ];
    for (row, state, status, after, calls) in table {
        let cell = format!("{row:?} on {state:?}");
        let model = GradingModel::new(grades);
        let (base, _guard) = grading_server(&model);
        let remediation = matches!(row, RemediateEqual | RemediateDifferent);
        drive_desk(&base, &model, state, remediation, &cell);
        model.hold(true);
        let (got_status, reply) = send_row(&base, row);
        let poll = get_json(&base, GRADING);
        model.release();
        settled_grading(&base);
        let got_calls = model.calls();
        assert_eq!(status, got_status, "{cell}: status");
        if let Some(reply) = &reply {
            assert_desk(&format!("{cell}, its own reply"), reply, after);
        }
        assert_desk(&format!("{cell}, the following poll"), &poll, after);
        assert_eq!(calls, got_calls, "{cell}: model calls");
    }

    let cell = "a different grade after a job ended unpolled";
    let model = GradingModel::new(grades);
    let (base, _guard) = grading_server(&model);
    let (path, body) = first_request(false);
    assert_eq!(
        200,
        post_json(&base, path, &body).status,
        "{cell}: setup start"
    );
    poll_until(&base, "/api/version", |_| {
        model.lines("ended.log").len() == 1
    });
    model.hold(true);
    let (path, body) = second_request(false);
    let started = Instant::now();
    let mut resp = post_json(&base, path, &body);
    while resp.status == 409 && started.elapsed() < HANG_BUDGET {
        resp = post_json(&base, path, &body);
    }
    let reply = reply_of(&resp);
    let poll = get_json(&base, GRADING);
    model.release();
    settled_grading(&base);
    let got_calls = model.calls();
    assert_eq!(200, resp.status, "{cell}: status");
    assert_desk(
        &format!("{cell}, its own reply"),
        &reply.unwrap_or_default(),
        Running("grading"),
    );
    assert_desk(
        &format!("{cell}, the following poll"),
        &poll,
        Running("grading"),
    );
    assert_eq!(2, got_calls, "{cell}: model calls");

    for (cell, path, body) in [
        (
            "a grading close without a readable body on a done desk",
            GRADING_CLOSE,
            "not json".to_string(),
        ),
        (
            "a refused grade on a done desk",
            GRADING,
            grade_body(DESK_SITTING, UNSERVED_DECK, "first answer")
                .replace("\"version\":1", "\"version\":2"),
        ),
    ] {
        let model = GradingModel::new(grades);
        let (base, _guard) = grading_server(&model);
        drive_desk(&base, &model, WasDone, false, cell);
        let before = get_json(&base, GRADING);
        let got_status = post_json(&base, path, &body).status;
        let poll = get_json(&base, GRADING);
        let got_calls = model.calls();
        assert_eq!(400, got_status, "{cell}: status");
        assert_eq!(
            before, poll,
            "{cell}: the following poll shows the same job"
        );
        assert_desk(cell, &poll, Done("results"));
        assert_eq!(1, got_calls, "{cell}: model calls");
    }
}

fn exam_view_fields(view: &serde_json::Value) -> serde_json::Value {
    let grades: Vec<serde_json::Value> = view["grades"]
        .as_array()
        .expect("grades is an array")
        .iter()
        .map(|grade| {
            serde_json::json!({
                "verdict": grade["verdict"],
                "feedback": grade["feedback"],
                "feedback_units": grade["feedback_units"],
                "missed": grade["missed"],
                "missed_units": grade["missed_units"],
                "points_units": grade["points_units"],
            })
        })
        .collect();
    let topics: Vec<serde_json::Value> = view["topics"]
        .as_array()
        .expect("topics is an array")
        .iter()
        .map(|topic| serde_json::json!({"pass": topic["pass"], "verdicts": topic["verdicts"]}))
        .collect();
    serde_json::json!({
        "grades": grades,
        "topics": topics,
        "verdicts": view["verdicts"],
        "mastered": view["mastered"],
    })
}

#[test]
fn a_fresh_server_grades_a_request_for_a_deck_it_does_not_serve_and_writes_nothing() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let grades_path = scripts.path().join("grades");
    std::fs::write(
        &grades_path,
        r#"{"grades":[{"verdict":"partial","feedback":"close, see `p1`","missed":["p1 in **full**"]}]}"#,
    )
    .unwrap();
    let fake = branching_exam_cli(scripts.path(), &grades_path);

    let (browser_base, _browser_guard) =
        spawn_full_server_fixture(Some(&fake), write_exam_deck_fixture, |_| {});
    prepare_exam(&browser_base, r#"{"deck":"examws/examdeck.md"}"#);
    let resp = post_json(
        &browser_base,
        "/api/exam/start",
        r#"{"deck":"examws/examdeck.md"}"#,
    );
    assert_eq!(200, resp.status, "browser: start");
    poll_until(&browser_base, "/api/exam", |b| b["phase"] == "answering");
    post_json(&browser_base, "/api/exam/grade", r#"{"text":"a1"}"#);
    let browser = poll_until(&browser_base, "/api/exam", |b| b["phase"] == "results");
    assert_eq!(
        (Some("PARTIAL"), 1),
        (
            browser["grades"][0]["verdict"].as_str(),
            browser["grades"][0]["missed_units"]
                .as_array()
                .map_or(0, Vec::len)
        ),
        "browser: one partial grade with one missed point: {browser}"
    );

    let (base, guard) = spawn_full_server_fixture(
        Some(&fake),
        |dir| {
            std::fs::write(
                dir.join("unstamped.md"),
                "---\nformat-version: 1\nid: \"deck-unstamped\"\n---\n## an unstamped card\nits answer\n",
            )
            .unwrap();
        },
        |_| {},
    );
    let _ = sync_root_id(&base);
    let before = snapshot_dir(guard.dir());

    let exam = alix::exam_carried::CarriedExam::parse(
        &serde_json::json!({
            "version": 1,
            "sitting": "sitting-carried",
            "deck": UNSERVED_DECK,
            "strictness": "balanced",
            "full": true,
            "unknown_cards": [],
            "topics": [{"topic_id": "topic-c", "fingerprint": "f", "label": "C", "cards": ["card-e1"]}],
            "questions": [{
                "topic_id": "topic-c",
                "idea": 1,
                "prompt": "Q1",
                "points": ["p1"],
                "shape": "instance",
                "mental_model": "",
            }],
            "ideas": {"version": 1, "topics": {}},
        })
        .to_string(),
    )
    .unwrap();
    let received = serde_json::json!({
        "exam": exam,
        "questions_units": exam.questions_units(),
    })
    .to_string();
    let mut held = alix::exam_carried::HeldExam::received(
        &received,
        alix::exam_carried::HeldStart {
            eligible: true,
            sourced: String::new(),
            unsourced_cards: Vec::new(),
            unsourced_topics: Vec::new(),
        },
    )
    .unwrap();
    held.set_answers(vec!["a1".to_string()], vec![true])
        .unwrap();
    let request = held.grade_request().unwrap().to_json().unwrap();
    let resp = post_json(&base, GRADING, &request);
    assert_eq!(200, resp.status, "carried: grade request accepted");
    let results = settled_grading(&base);
    let after = snapshot_dir(guard.dir());
    assert_eq!("results", results["phase"], "carried: graded: {results}");
    assert!(
        before == after,
        "carried: the served folder is byte-identical across the grade; changed: {:?}",
        after
            .keys()
            .chain(before.keys())
            .filter(|path| before.get(*path) != after.get(*path))
            .collect::<Vec<_>>()
    );

    let reply: alix::exam_carried::GradingReply = serde_json::from_value(results.clone()).unwrap();
    held.store_result(&reply, 1).unwrap();
    let joined = serde_json::to_value(held.view().result.expect("a stored result joins")).unwrap();
    assert_eq!(
        exam_view_fields(&browser),
        exam_view_fields(&joined),
        "carried: the joined result equals the browser's results; browser {browser}, joined {joined}"
    );
}

#[test]
fn each_refused_grading_request_is_400_or_413_past_its_cap_and_the_desk_is_unchanged() {
    let _lock = exec_lock();
    let model = GradingModel::new(r#"{"grades":[{"verdict":"pass","feedback":"ok","missed":[]}]}"#);
    let (base, _guard) = grading_server(&model);
    let grade = |edit: &dyn Fn(&mut serde_json::Value)| {
        let mut body: serde_json::Value =
            serde_json::from_str(&grade_body(DESK_SITTING, UNSERVED_DECK, "an answer")).unwrap();
        edit(&mut body);
        body.to_string().into_bytes()
    };
    let remediation = |edit: &dyn Fn(&mut serde_json::Value)| {
        let mut body: serde_json::Value =
            serde_json::from_str(&remediation_body(DESK_SITTING, UNSERVED_DECK, "gap-one"))
                .unwrap();
        edit(&mut body);
        body.to_string().into_bytes()
    };
    let refusals: Vec<(&str, &str, Vec<u8>)> = vec![
        ("grade: not json", GRADING, b"not json".to_vec()),
        (
            "grade: an unknown field",
            GRADING,
            grade(&|b| b["extra"] = 1.into()),
        ),
        (
            "grade: another version",
            GRADING,
            grade(&|b| b["version"] = 2.into()),
        ),
        (
            "grade: no question",
            GRADING,
            grade(&|b| {
                b["questions"] = serde_json::json!([]);
                b["answers"] = serde_json::json!([]);
            }),
        ),
        (
            "grade: more answers than questions",
            GRADING,
            grade(&|b| b["answers"] = serde_json::json!(["a", "b"])),
        ),
        (
            "grade: topics not numbered from 0",
            GRADING,
            grade(&|b| b["questions"][0]["topic"] = 1.into()),
        ),
        (
            "grade: topics with a gap",
            GRADING,
            grade(&|b| {
                b["questions"] = serde_json::json!([
                    {"topic": 0, "prompt": "Q1", "points": ["p1"]},
                    {"topic": 2, "prompt": "Q2", "points": ["p2"]},
                ]);
                b["answers"] = serde_json::json!(["a", "b"]);
            }),
        ),
        (
            "grade: a topic numbered 18446744073709551615",
            GRADING,
            grade(&|b| b["questions"][0]["topic"] = u64::MAX.into()),
        ),
        (
            "grade: answers over 256 KiB",
            GRADING,
            grade(&|b| b["answers"] = serde_json::json!(["x".repeat(256 * 1024 + 1)])),
        ),
        (
            "grade: a valid body of 4 MiB and one byte",
            GRADING,
            padded_to(
                &grade_body(DESK_SITTING, UNSERVED_DECK, "a padded answer"),
                GRADING_BODY_LIMIT + 1,
            ),
        ),
        (
            "remediate: not json",
            GRADING_REMEDIATE,
            b"not json".to_vec(),
        ),
        (
            "remediate: an unknown field",
            GRADING_REMEDIATE,
            remediation(&|b| b["extra"] = 1.into()),
        ),
        (
            "remediate: no topic",
            GRADING_REMEDIATE,
            remediation(&|b| b["topics"] = serde_json::json!([])),
        ),
        (
            "remediate: a topic without a gap",
            GRADING_REMEDIATE,
            remediation(&|b| b["topics"][0]["gaps"] = serde_json::json!([])),
        ),
        (
            "remediate: a valid body of 4 MiB and one byte",
            GRADING_REMEDIATE,
            padded_to(
                &remediation_body(DESK_SITTING, UNSERVED_DECK, "gap-padded"),
                GRADING_BODY_LIMIT + 1,
            ),
        ),
    ];

    let idle = get_json(&base, GRADING);
    assert_eq!("idle", idle["phase"], "idle desk: setup: {idle}");
    for (row, path, body) in &refusals {
        let status = post_bytes(&base, path, body).status;
        let poll = get_json(&base, GRADING);
        let expected = if body.len() > GRADING_BODY_LIMIT {
            413
        } else {
            400
        };
        assert_eq!(expected, status, "idle desk, {row}: status");
        assert_eq!(idle, poll, "idle desk, {row}: the desk is unchanged");
    }
    assert_eq!(0, model.calls(), "idle desk: no refusal calls the model");

    let resp = post_json(
        &base,
        GRADING,
        &grade_body(DESK_SITTING, UNSERVED_DECK, "an answer"),
    );
    assert_eq!(200, resp.status, "done desk: setup start");
    let done = settled_grading(&base);
    assert_eq!("results", done["phase"], "done desk: setup: {done}");
    for (row, path, body) in &refusals {
        let status = post_bytes(&base, path, body).status;
        let poll = get_json(&base, GRADING);
        let expected = if body.len() > GRADING_BODY_LIMIT {
            413
        } else {
            400
        };
        assert_eq!(expected, status, "done desk, {row}: status");
        assert_eq!(done, poll, "done desk, {row}: the same job and phase");
    }
    assert_eq!(1, model.calls(), "done desk: no refusal calls the model");

    for (row, path, body) in [
        (
            "grade: a valid body of exactly 4 MiB",
            GRADING,
            grade_body(DESK_SITTING, UNSERVED_DECK, "another answer"),
        ),
        (
            "remediate: a valid body of exactly 4 MiB",
            GRADING_REMEDIATE,
            remediation_body(DESK_SITTING, UNSERVED_DECK, "gap-exact"),
        ),
    ] {
        let status = post_bytes(&base, path, &padded_to(&body, GRADING_BODY_LIMIT)).status;
        let settled = settled_grading(&base);
        assert_eq!(200, status, "{row}: accepted, desk {settled}");
    }
    assert_eq!(
        3,
        model.calls(),
        "the two accepted bodies each call the model"
    );
}

fn effort_of(args: &str) -> Option<&str> {
    let mut words = args.split(' ');
    words.find(|word| *word == "--effort")?;
    words.next()
}

#[test]
fn grading_uses_the_workspace_effort_for_a_served_deck_and_the_global_one_otherwise() {
    let _lock = exec_lock();
    let model = GradingModel::new(r#"{"grades":[{"verdict":"pass","feedback":"ok","missed":[]}]}"#);
    let (base, _guard) = spawn_full_server_fixture(
        Some(&model.fake),
        |dir| {
            write_exam_deck_fixture(dir);
            std::fs::write(
                dir.join(EXAM_WS).join("alix.local.toml"),
                "[exam]\neffort = \"workspace-effort\"\n",
            )
            .unwrap();
        },
        |opts| opts.exam.effort = Some("global-effort".to_string()),
    );

    let served = "examws/examdeck.md";
    let steps = [
        (
            "grade, served deck",
            GRADING,
            grade_body("sitting-a", served, "a"),
            "workspace-effort",
        ),
        (
            "grade, unserved deck",
            GRADING,
            grade_body("sitting-b", UNSERVED_DECK, "a"),
            "global-effort",
        ),
        (
            "remediate, served deck",
            GRADING_REMEDIATE,
            remediation_body("sitting-c", served, "gap-c"),
            "workspace-effort",
        ),
        (
            "remediate, unserved deck",
            GRADING_REMEDIATE,
            remediation_body("sitting-d", UNSERVED_DECK, "gap-d"),
            "global-effort",
        ),
    ];
    for (index, (step, path, body, effort)) in steps.iter().enumerate() {
        let status = post_json(&base, path, body).status;
        let settled = settled_grading(&base);
        let calls = model.lines("calls.log");
        assert_eq!(200, status, "{step}: status, desk {settled}");
        assert_eq!(
            index + 1,
            calls.len(),
            "{step}: one call per step: {calls:?}"
        );
        assert_eq!(
            Some(*effort),
            effort_of(&calls[index]),
            "{step}: the call's effort: {}",
            calls[index]
        );
    }
}

#[test]
fn the_grading_call_names_no_allowed_tool() {
    let _lock = exec_lock();
    let model = GradingModel::new(r#"{"grades":[{"verdict":"pass","feedback":"ok","missed":[]}]}"#);
    let (base, _guard) = grading_server(&model);

    let resp = post_json(
        &base,
        "/api/remote/ask",
        r#"{"card":{"deck_id":"deck-sample","card_id":"card-s1","subject":"sample.md","front":"2 + 2","back":["4"],"at":null},
            "history":[],"question":"why?"}"#,
    );
    assert_eq!(200, resp.status, "control: a tutor question starts");
    poll_until(&base, "/api/remote/ask", |b| b["thinking"] == false);

    let resp = post_json(
        &base,
        GRADING,
        &grade_body(DESK_SITTING, UNSERVED_DECK, "a"),
    );
    assert_eq!(200, resp.status, "grade: status");
    let settled = settled_grading(&base);
    assert_eq!("results", settled["phase"], "grade: settled: {settled}");

    let calls = model.lines("calls.log");
    assert_eq!(
        2,
        calls.len(),
        "one tutor call and one grading call: {calls:?}"
    );
    assert!(
        calls[0].contains("--allowedTools"),
        "control: the tutor call names its allowed tools: {}",
        calls[0]
    );
    assert!(
        !calls[1].contains("--allowedTools")
            && !calls[1].contains("WebFetch")
            && !calls[1].contains("WebSearch"),
        "grade: the grading call names no allowed tool: {}",
        calls[1]
    );
}

#[test]
fn a_remediation_on_a_freshly_started_server_returns_cards_per_topic_number() {
    let _lock = exec_lock();
    let model = GradingModel::new(r#"{"grades":[{"verdict":"pass","feedback":"ok","missed":[]}]}"#);
    let (base, _guard) = grading_server(&model);

    let body = serde_json::json!({
        "sitting": DESK_SITTING,
        "deck": UNSERVED_DECK,
        "topics": [
            {"topic": 1, "gaps": ["gap-bee"]},
            {"topic": 0, "gaps": ["gap-ay"]},
        ],
    })
    .to_string();
    let resp = post_json(&base, GRADING_REMEDIATE, &body);
    assert_eq!(200, resp.status, "remediate: status");
    let remediated = settled_grading(&base);
    assert_eq!(
        "remediated", remediated["phase"],
        "remediate: settled: {remediated}"
    );
    let entries = remediated["cards_by_topic"]
        .as_array()
        .expect("cards_by_topic is an array");
    let pairs: Vec<(u64, bool)> = entries
        .iter()
        .zip(["gap-bee", "gap-ay"])
        .map(|(entry, gap)| {
            (
                entry["topic"].as_u64().unwrap_or(u64::MAX),
                entry["cards"]
                    .as_str()
                    .is_some_and(|cards| cards.contains(gap)),
            )
        })
        .collect();
    assert_eq!(
        vec![(1, true), (0, true)],
        pairs,
        "remediate: each card set comes back under the number of the topic whose gaps made it: {remediated}"
    );
    assert_eq!(2, model.calls(), "remediate: one call per topic");
}

fn settled_within_budget(base: &str) -> Option<serde_json::Value> {
    let started = Instant::now();
    while started.elapsed() < HANG_BUDGET {
        let poll = get_json(base, GRADING);
        if poll["thinking"] == false {
            return Some(poll);
        }
    }
    None
}

#[test]
fn a_running_grading_job_reports_no_estimate_and_its_elapsed_seconds_until_it_ends() {
    let _lock = exec_lock();
    let model = GradingModel::new(
        r#"{"grades":[{"verdict":"fail","feedback":"no","missed":["gap-one"]}]}"#,
    );
    let (base, _guard) = grading_server(&model);
    for (step, (path, body)) in [
        ("grade", first_request(false)),
        ("remediate", first_request(true)),
    ] {
        model.hold(true);
        let resp = post_json(&base, path, &body);
        let reply = reply_of(&resp).unwrap_or_default();
        let running = get_json(&base, GRADING);
        model.release_one();
        let ended = settled_within_budget(&base)
            .unwrap_or_else(|| panic!("{step}: the job did not end within {HANG_BUDGET:?}"));
        assert_eq!(200, resp.status, "{step}: status");
        for (when, value) in [
            ("its own reply", &reply),
            ("a poll while it runs", &running),
        ] {
            assert_eq!(
                (true, serde_json::Value::Null, true),
                (
                    value["thinking"] == true,
                    value["estimate"].clone(),
                    value["elapsed"].is_u64()
                ),
                "{step}, {when}: thinking, estimate and whole elapsed seconds: {value}"
            );
        }
        assert_eq!(
            (false, serde_json::Value::Null, serde_json::Value::Null),
            (
                ended["thinking"] == true,
                ended["estimate"].clone(),
                ended["elapsed"].clone()
            ),
            "{step}, a poll after it ended: thinking, estimate and elapsed: {ended}"
        );
    }
}

#[test]
fn closing_a_running_grading_job_ends_its_model_call() {
    let _lock = exec_lock();
    let model = GradingModel::new(r#"{"grades":[{"verdict":"pass","feedback":"ok","missed":[]}]}"#);
    let (base, _guard) = grading_server(&model);
    model.hold(true);
    let (path, body) = first_request(false);
    let started = post_json(&base, path, &body).status;
    poll_until(&base, "/api/version", |_| model.calls() == 1);
    let closed = post_json(
        &base,
        GRADING_CLOSE,
        &serde_json::json!({ "sitting": DESK_SITTING }).to_string(),
    )
    .status;
    model.release_one();
    let (path, body) = second_request(false);
    let restarted = post_json(&base, path, &body).status;
    let settled = settled_within_budget(&base);
    model.release();
    assert_eq!(
        (200, 200, 200),
        (started, closed, restarted),
        "start, close and second start: statuses"
    );
    assert!(
        settled
            .as_ref()
            .is_some_and(|poll| poll["phase"] == "results"),
        "the second job takes the one release line, so the closed job's call does not \
         wait on it: {settled:?}, calls {:?}",
        model.lines("calls.log")
    );
}

fn api_routes_in_the_route_table() -> Vec<(&'static str, String)> {
    serve::ROUTES
        .iter()
        .filter(|route| route.path.starts_with("/api/"))
        .map(|route| {
            let method = match route.method {
                RouteMethod::Get | RouteMethod::StateChangingGet => "GET",
                RouteMethod::Post => "POST",
            };
            (method, route.path.to_string())
        })
        .collect()
}

fn folder_bytes(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.push((path.clone(), std::fs::read(&path).unwrap()));
            }
        }
    }
    files.sort();
    files
}

/// What a page on another site can send without a preflight: a POST whose
/// content type is one of the three a form may use, carrying JSON text.
#[test]
fn a_cross_site_simple_request_is_refused_and_changes_nothing() {
    for content_type in ["text/plain", "application/x-www-form-urlencoded"] {
        let (base, guard) = spawn_test_server_fixture(TEST_TOKEN, |dir| {
            std::fs::write(
                dir.join("throwaway.md"),
                FIXTURE_DECK.replace("deck-sample", "deck-throwaway"),
            )
            .unwrap();
        });
        let cross_site = |path: &str, body: &str| {
            http_without_token(
                &base,
                "POST",
                path,
                &[
                    ("Content-Type", content_type),
                    ("Origin", "https://example.org"),
                ],
                body.as_bytes(),
            )
        };

        let select = cross_site("/api/select", r#"{"deck":"sample.md"}"#);
        let state = get_json(&base, "/api/state");
        assert_eq!(
            (403, true),
            (select.status, state["card"].is_null()),
            "{content_type} select: status and whether no session opened: {state}"
        );

        for path in ["/api/library/remove/preview", "/api/library/remove"] {
            let resp = cross_site(path, r#"{"name":"throwaway.md"}"#);
            assert_eq!(
                (403, true),
                (resp.status, guard.dir().join("throwaway.md").exists()),
                "{content_type} {path}: status and whether the deck file is still there"
            );
        }
    }
}

#[test]
fn law_every_api_route_refuses_a_foreign_origin_and_changes_nothing() {
    let (base, guard) = spawn_test_server();
    let authority = base.strip_prefix("http://").unwrap();
    let port = authority.rsplit(':').next().unwrap();
    let rebound = format!("http://evil.example:{port}");
    let other_port = "http://127.0.0.1:1".to_string();
    let foreign = ["https://example.org", "null", &rebound, &other_port];

    let routes = api_routes_in_the_route_table();
    assert!(
        routes.len() > 80,
        "the route table holds only {} API routes",
        routes.len()
    );
    assert_eq!(200, http(&base, "GET", "/api/decks", &[], &[]).status);
    let state_before = get_json(&base, "/api/state");
    let files_before = folder_bytes(guard.dir());

    let mut failures = Vec::new();
    for (method, path) in &routes {
        for origin in foreign {
            let resp = without_a_transfer_tool(path, || {
                http(
                    &base,
                    method,
                    path,
                    &[
                        ("Content-Type", "text/plain"),
                        ("Origin", origin),
                        ("X-Alix-Study-Revision", "0"),
                    ],
                    br#"{"deck":"sample.md","name":"sample.md"}"#,
                )
            });
            let body = String::from_utf8_lossy(&resp.body).to_string();
            if resp.status != 403 || body != r#"{"error":"foreign origin"}"# {
                failures.push(format!(
                    "{method} {path} Origin: {origin} -> {} {body:.60}",
                    resp.status
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} request(s) with a foreign Origin were not refused:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert_eq!(
        state_before,
        get_json(&base, "/api/state"),
        "no refused request may open or move a session"
    );
    assert!(
        files_before == folder_bytes(guard.dir()),
        "no refused request may write, create, or delete a file in the served folder"
    );
}

#[test]
fn law_every_api_route_refuses_a_request_without_the_token_and_changes_nothing() {
    let (base, guard) = spawn_test_server();
    let wrong_token = "fedcba9876543210fedcba9876543210";
    let wrong_bearer = format!("Bearer {wrong_token}");

    let routes = api_routes_in_the_route_table();
    assert!(
        routes.len() > 80,
        "the route table holds only {} API routes",
        routes.len()
    );
    assert_eq!(200, http(&base, "GET", "/api/decks", &[], &[]).status);
    let state_before = get_json(&base, "/api/state");
    let files_before = folder_bytes(guard.dir());

    let mut failures = Vec::new();
    for (method, path) in &routes {
        let with_wrong_query = format!("{path}?token={wrong_token}");
        let with_right_query = format!("{path}?token={TEST_TOKEN}");
        let rows: [(&str, &str, Option<&str>); 4] = [
            ("no token", path, None),
            ("a wrong bearer token", path, Some(&wrong_bearer)),
            ("a wrong query token", &with_wrong_query, None),
            ("the token only as a query", &with_right_query, None),
        ];
        for (label, target, authorization) in rows {
            let mut headers = vec![
                ("Content-Type", "application/json"),
                ("X-Alix-Study-Revision", "0"),
            ];
            if let Some(authorization) = authorization {
                headers.push(("Authorization", authorization));
            }
            let resp = without_a_transfer_tool(path, || {
                http_without_token(
                    &base,
                    method,
                    target,
                    &headers,
                    br#"{"deck":"sample.md","name":"sample.md"}"#,
                )
            });
            if resp.status != 401 || !resp.body.is_empty() {
                failures.push(format!(
                    "{method} {path} with {label} -> {} {:.60}",
                    resp.status,
                    String::from_utf8_lossy(&resp.body)
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} request(s) without the token were not refused:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert_eq!(
        state_before,
        get_json(&base, "/api/state"),
        "no refused request may open or move a session"
    );
    assert!(
        files_before == folder_bytes(guard.dir()),
        "no refused request may write, create, or delete a file in the served folder"
    );
}

#[test]
fn a_request_from_the_servers_own_origin_or_with_no_origin_is_served() {
    let (base, _guard) = spawn_test_server();
    let authority = base.strip_prefix("http://").unwrap();
    let own = format!("http://{authority}");
    let own_behind_tls = format!("https://{authority}");
    let rows: [(&str, Option<&str>); 3] = [
        ("no Origin header", None),
        ("the served page's origin", Some(&own)),
        (
            "the same authority behind a TLS proxy",
            Some(&own_behind_tls),
        ),
    ];
    for (label, origin) in rows {
        let mut headers = vec![("Content-Type", "application/json")];
        if let Some(origin) = origin {
            headers.push(("Origin", origin));
        }
        let decks = http(&base, "GET", "/api/decks", &headers, &[]);
        let select = http(
            &base,
            "POST",
            "/api/select",
            &headers,
            br#"{"deck":"sample.md"}"#,
        );
        assert_eq!(
            (200, 200),
            (decks.status, select.status),
            "{label}: GET /api/decks and POST /api/select"
        );
    }
}

const UNREAD_BODY: usize = 1024 * 1024;

fn read_one_response(stream: &mut TcpStream, method: &str) -> Result<u16, String> {
    let mut raw = Vec::new();
    let mut byte = [0u8; 1];
    while !raw.ends_with(b"\r\n\r\n") {
        match stream.read(&mut byte) {
            Ok(0) => return Err(format!("closed after {} bytes of the head", raw.len())),
            Ok(_) => raw.push(byte[0]),
            Err(error) => {
                return Err(format!(
                    "{:?} after {} bytes of the head",
                    error.kind(),
                    raw.len()
                ));
            }
        }
    }
    let head = String::from_utf8_lossy(&raw).to_lowercase();
    let status = head
        .get(9..12)
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| format!("no status line: {head:?}"))?;
    if method == "HEAD" {
        return Ok(status);
    }
    if head.contains("transfer-encoding: chunked") {
        let mut tail = Vec::new();
        while !tail.ends_with(b"0\r\n\r\n") {
            match stream.read(&mut byte) {
                Ok(1) => tail.push(byte[0]),
                Ok(_) => return Err("closed inside a chunked body".to_string()),
                Err(error) => return Err(format!("{:?} inside a chunked body", error.kind())),
            }
        }
        return Ok(status);
    }
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"))
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; length];
    stream
        .read_exact(&mut body)
        .map_err(|error| format!("{:?} inside a {length}-byte body", error.kind()))?;
    Ok(status)
}

fn concrete_path(pattern: &str) -> String {
    match pattern.split_once("{*") {
        Some((prefix, _)) => format!("{prefix}x"),
        None => pattern.to_string(),
    }
}

fn allowed_by_path() -> Vec<(&'static str, std::collections::BTreeSet<String>)> {
    let mut paths: Vec<(&'static str, std::collections::BTreeSet<String>)> = Vec::new();
    for route in serve::ROUTES {
        let methods: &[&str] = match route.method {
            RouteMethod::Get => &["GET", "HEAD"],
            RouteMethod::StateChangingGet => &["GET"],
            RouteMethod::Post => &["POST"],
        };
        let index = match paths.iter().position(|(path, _)| *path == route.path) {
            Some(index) => index,
            None => {
                paths.push((route.path, Default::default()));
                paths.len() - 1
            }
        };
        paths[index]
            .1
            .extend(methods.iter().map(|method| method.to_string()));
    }
    paths
}

fn allow_of(resp: &HttpResp) -> std::collections::BTreeSet<String> {
    resp.header("Allow")
        .unwrap_or_default()
        .split(',')
        .map(|method| method.trim().to_string())
        .filter(|method| !method.is_empty())
        .collect()
}

fn allowed_at(path: &str) -> std::collections::BTreeSet<String> {
    allowed_by_path()
        .into_iter()
        .find(|(pattern, _)| concrete_path(pattern) == path)
        .map(|(_, allowed)| allowed)
        .unwrap_or_default()
}

fn get_routes(method: RouteMethod) -> Vec<String> {
    serve::ROUTES
        .iter()
        .filter(|route| route.method == method)
        .map(|route| concrete_path(route.path))
        .collect()
}

#[test]
fn law_every_known_path_answers_a_method_it_does_not_take_with_405_and_its_allow() {
    let (base, _guard) = spawn_test_server();
    let mut failures = Vec::new();
    let mut checked = 0;
    for (pattern, allowed) in allowed_by_path() {
        let path = concrete_path(pattern);
        for method in ["GET", "HEAD", "POST", "PUT", "DELETE", "PATCH"] {
            if allowed.contains(method) {
                continue;
            }
            checked += 1;
            let resp = http(&base, method, &path, &[], &[]);
            if resp.status != 405 || allow_of(&resp) != allowed {
                failures.push(format!(
                    "{method} {path}: {} with Allow {:?}, wanted 405 with {allowed:?}",
                    resp.status,
                    resp.header("Allow")
                ));
            }
        }
    }
    assert!(
        checked > 300,
        "only {checked} wrong-method requests were sent"
    );
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn law_a_read_only_get_route_answers_head_like_get_and_a_state_changing_one_refuses_it() {
    let (base, guard) = spawn_test_server();
    assert_eq!(
        200,
        http(&base, "GET", "/health", &[], &[]).status,
        "the server has finished starting"
    );
    let read_only = get_routes(RouteMethod::Get);
    let state_changing = get_routes(RouteMethod::StateChangingGet);
    assert!(
        read_only.len() > 20 && state_changing.len() > 10,
        "{} read-only and {} state-changing GET routes",
        read_only.len(),
        state_changing.len()
    );
    let mut failures = Vec::new();
    for path in &read_only {
        let before = folder_bytes(guard.dir());
        let head = http(&base, "HEAD", path, &[], &[]);
        let after = folder_bytes(guard.dir());
        let get = http(&base, "GET", path, &[], &[]);
        if before != after {
            let changed: Vec<&PathBuf> = after
                .iter()
                .filter(|file| !before.contains(file))
                .chain(before.iter().filter(|file| !after.contains(file)))
                .map(|(file, _)| file)
                .collect();
            failures.push(format!(
                "HEAD {path} changed the served folder: {changed:?}"
            ));
        }
        if !head.body.is_empty() {
            failures.push(format!("HEAD {path} sent {} body bytes", head.body.len()));
        }
        let length = |resp: &HttpResp| resp.header("Content-Length").map(str::to_string);
        if (head.status, length(&head)) != (get.status, length(&get)) {
            failures.push(format!(
                "{path}: HEAD {} length {:?}, GET {} length {:?}",
                head.status,
                length(&head),
                get.status,
                length(&get)
            ));
        }
    }
    for path in &state_changing {
        let before = folder_bytes(guard.dir());
        let head = http(&base, "HEAD", path, &[], &[]);
        let after = folder_bytes(guard.dir());
        let allowed = allowed_at(path);
        if (
            head.status,
            allow_of(&head),
            head.body.len(),
            before == after,
        ) != (405, allowed.clone(), 0, true)
            || allowed.contains("HEAD")
            || !allowed.contains("GET")
        {
            failures.push(format!(
                "HEAD {path}: {} with Allow {:?}, {} body bytes, folder unchanged: {}",
                head.status,
                head.header("Allow"),
                head.body.len(),
                before == after
            ));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn law_a_refusal_carries_nothing_the_routing_adds() {
    let (base, _guard) = spawn_test_server();
    let requests = [
        ("a wrong method on a known /api path", "PUT", "/api/version"),
        ("HEAD on a GET /api route", "HEAD", "/api/version"),
        ("an unknown /api path", "GET", "/api/no-such-route"),
    ];
    let mut failures = Vec::new();
    for (label, method, path) in requests {
        let without_token = http_without_token(&base, method, path, &[], &[]);
        if (
            without_token.status,
            without_token.header("Allow"),
            without_token.body.len(),
        ) != (401, None, 0)
        {
            failures.push(format!(
                "{label} without the token: {} with Allow {:?} and {} body bytes",
                without_token.status,
                without_token.header("Allow"),
                without_token.body.len()
            ));
        }
        let foreign = http(
            &base,
            method,
            path,
            &[("Origin", "http://elsewhere.example")],
            &[],
        );
        if (foreign.status, foreign.header("Allow")) != (403, None) {
            failures.push(format!(
                "{label} from a foreign Origin: {} with Allow {:?}",
                foreign.status,
                foreign.header("Allow")
            ));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn the_open_routes_answer_as_before_without_the_token() {
    let (base, _guard) = spawn_test_server();
    let rows = [
        ("/health", "GET", "/health", vec![], 200, None),
        (
            "/health from a foreign Origin",
            "GET",
            "/health",
            vec![("Origin", "http://elsewhere.example")],
            200,
            None,
        ),
        (
            "a wrong method on /health",
            "PUT",
            "/health",
            vec![],
            405,
            Some("GET,HEAD"),
        ),
        ("a static asset", "GET", "/theme.css", vec![], 200, None),
        (
            "an unknown page path",
            "GET",
            "/no-such-page",
            vec![],
            404,
            None,
        ),
        (
            "an unknown picture",
            "GET",
            "/img/no-such-key",
            vec![],
            410,
            None,
        ),
    ];
    let mut failures = Vec::new();
    for (label, method, path, headers, status, allow) in rows {
        let resp = http_without_token(&base, method, path, &headers, &[]);
        if (resp.status, resp.header("Allow")) != (status, allow) {
            failures.push(format!(
                "{label}: {} with Allow {:?}, wanted {status} with {allow:?}",
                resp.status,
                resp.header("Allow")
            ));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn law_a_request_body_the_server_never_reads_leaves_the_connection_usable() {
    let (base, _guard) = spawn_test_server();
    let host = base.strip_prefix("http://").unwrap().to_string();
    let bearer = format!("Authorization: Bearer {TEST_TOKEN}\r\n");
    let rows: [(&str, &str, &str, String, u16); 10] = [
        (
            "an Unread POST route",
            "POST",
            "/api/deselect",
            bearer.clone(),
            200,
        ),
        (
            "a body past its cap",
            "POST",
            "/api/select",
            bearer.clone(),
            413,
        ),
        (
            "a GET route sent with a body",
            "GET",
            "/api/version",
            bearer.clone(),
            200,
        ),
        (
            "a wrong method on a known path",
            "GET",
            "/api/grade",
            bearer.clone(),
            405,
        ),
        (
            "a method no route takes",
            "PUT",
            "/api/version",
            bearer.clone(),
            405,
        ),
        (
            "a HEAD on a read-only GET route",
            "HEAD",
            "/api/keys",
            bearer.clone(),
            200,
        ),
        (
            "a HEAD on a state-changing GET route",
            "HEAD",
            "/api/ask",
            bearer.clone(),
            405,
        ),
        (
            "an unknown path",
            "POST",
            "/api/no-such-route",
            bearer.clone(),
            404,
        ),
        (
            "a foreign Origin",
            "POST",
            "/api/deselect",
            format!("{bearer}Origin: http://elsewhere.example\r\n"),
            403,
        ),
        (
            "a missing token",
            "POST",
            "/api/deselect",
            String::new(),
            401,
        ),
    ];
    let mut failures = Vec::new();
    for (row, method, path, headers, expected) in rows {
        let mut stream = TcpStream::connect(&host).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream
            .write_all(
                format!(
                    "{method} {path} HTTP/1.1\r\nHost: {host}\r\n{headers}Content-Type: application/json\r\nContent-Length: {UNREAD_BODY}\r\n\r\n"
                )
                .as_bytes(),
            )
            .unwrap();
        stream.flush().unwrap();
        if let Err(error) = stream.write_all(&vec![b' '; UNREAD_BODY]) {
            failures.push(format!(
                "{row}: writing the body failed: {:?}",
                error.kind()
            ));
            continue;
        }
        match read_one_response(&mut stream, method) {
            Ok(status) if status == expected => {}
            Ok(status) => {
                failures.push(format!("{row}: first answer {status}, expected {expected}"))
            }
            Err(error) => {
                failures.push(format!("{row}: first answer unreadable: {error}"));
                continue;
            }
        }
        let second = format!("GET /api/version HTTP/1.1\r\nHost: {host}\r\n{bearer}\r\n");
        if let Err(error) = stream.write_all(second.as_bytes()) {
            failures.push(format!(
                "{row}: second request not sent: {:?}",
                error.kind()
            ));
            continue;
        }
        match read_one_response(&mut stream, "GET") {
            Ok(200) => {}
            other => failures.push(format!(
                "{row}: second request on the same connection: {other:?}"
            )),
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn head_does_not_consume_the_tutors_note_saved_status() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let fake = fake_reply(scripts.path(), "the condensed insight");
    let (base, guard) = spawn_full_server(Some(&fake));
    let sidecar = guard.dir().join("sample.local.md");
    assert_eq!(
        200,
        post_json(
            &base,
            "/api/select",
            r#"{"deck":"sample.md","depth":"recall"}"#
        )
        .status
    );
    assert_eq!(
        200,
        post_gated(&base, "/api/ask", r#"{"question":"why?"}"#).status
    );
    poll_until(&base, "/api/ask", |dto| dto["thinking"] == false);
    assert_eq!(200, post_gated(&base, "/api/ask/note", "{}").status);
    assert!(!sidecar.exists());
    let deadline = Instant::now() + Duration::from_secs(5);
    while !sidecar.exists() && Instant::now() < deadline {
        let head = http(&base, "HEAD", "/api/ask", &[], &[]);
        assert_eq!(
            (405, allowed_at("/api/ask")),
            (head.status, allow_of(&head))
        );
        assert!(head.body.is_empty());
    }
    let written = sidecar.exists();
    let next = poll_until(&base, "/api/ask", |dto| dto["thinking"] == false);
    let note = std::fs::read_to_string(sidecar).unwrap();
    drop(guard);
    drop(scripts);
    assert!(note.contains("the condensed insight"));
    assert_eq!(
        (false, Some("note saved")),
        (written, next["status"].as_str()),
        "sidecar before first status GET, status on that GET"
    );
}

#[test]
fn head_does_not_save_augmentations_or_start_the_next_model_call() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let (fake, last_prompt) = fake_reply_capturing_prompt(scripts.path(), r#"{"0":"a note"}"#);
    let (base, guard) = spawn_full_server(Some(&fake));
    let deck = alix::deck::Deck::load(guard.dir().join("choice.md")).unwrap();
    let cache = AugmentCache::open_for_deck(&deck).unwrap();
    assert_eq!(
        200,
        post_json(&base, "/api/augment/open", r#"{"deck":"choice.md"}"#).status
    );
    let start = post_json(
        &base,
        "/api/augment/generate",
        r#"{"targets":[{"target":"notes"},{"target":"choices","with":"second-batch-only"}]}"#,
    );
    assert_eq!(200, start.status);
    let second_started = || {
        std::fs::read_to_string(&last_prompt)
            .is_ok_and(|prompt| prompt.contains("second-batch-only"))
    };
    let before = std::fs::read(cache.path()).ok();
    assert!(!second_started());
    let deadline = Instant::now() + Duration::from_secs(5);
    while !second_started() && Instant::now() < deadline {
        let head = http(&base, "HEAD", "/api/augment", &[], &[]);
        assert_eq!(
            (405, allowed_at("/api/augment")),
            (head.status, allow_of(&head))
        );
        assert!(head.body.is_empty());
    }
    let started = second_started();
    let saved = before != std::fs::read(cache.path()).ok();
    // Only now allow ordinary GETs to settle both workers, even on failure.
    poll_until(&base, "/api/augment", |dto| {
        dto["busy"].is_null() && dto["queued"].as_array().is_some_and(Vec::is_empty)
    });
    let control = second_started();
    drop(guard);
    drop(scripts);
    assert!(control, "the second target must actually be runnable");
    assert!(
        !saved && !started,
        "before the first GET, HEAD changed cache: {saved}, started second model call: {started}"
    );
}

#[test]
fn law_head_on_every_read_only_get_route_neither_writes_nor_takes_a_pending_tutor_note() {
    let _lock = exec_lock();
    let scripts = TempDir::new().unwrap();
    let out = scripts.path().join("fake-reply");
    let runs = scripts.path().join("runs.log");
    std::fs::write(&out, "the condensed insight").unwrap();
    let fake = scripts.path().join("fake-claude");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\n[ \"$1\" = --version ] && exit 0\ncat > /dev/null\ncat {out}\necho run >> {runs}\n",
            out = out.display(),
            runs = runs.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let finished_runs = || {
        std::fs::read_to_string(&runs)
            .map(|log| log.lines().count())
            .unwrap_or(0)
    };
    let (base, guard) = spawn_full_server(Some(&fake));
    let sidecar = guard.dir().join("sample.local.md");
    let read_only = get_routes(RouteMethod::Get);
    let sweep = || {
        for path in &read_only {
            http(&base, "HEAD", path, &[], &[]);
        }
    };
    assert_eq!(
        200,
        post_json(
            &base,
            "/api/select",
            r#"{"deck":"sample.md","depth":"recall"}"#
        )
        .status
    );
    assert_eq!(
        200,
        post_gated(&base, "/api/ask", r#"{"question":"why?"}"#).status
    );
    poll_until(&base, "/api/ask", |dto| dto["thinking"] == false);
    assert_eq!(200, post_gated(&base, "/api/ask/note", "{}").status);
    let before = folder_bytes(guard.dir());
    let mut sweeps = 0;
    while finished_runs() < 2 && sweeps < 500 {
        sweep();
        sweeps += 1;
    }
    let runs_after_sweeps = finished_runs();
    sweep();
    sweep();
    let after = folder_bytes(guard.dir());
    let next = poll_until(&base, "/api/ask", |dto| dto["thinking"] == false);
    let noted = std::fs::read_to_string(&sidecar).unwrap_or_default();
    drop(guard);
    drop(scripts);
    assert!(
        runs_after_sweeps == 2,
        "the condensing model call finished: {runs_after_sweeps} runs after {sweeps} sweeps"
    );
    assert!(
        before == after,
        "a HEAD sweep over {} read-only routes changed the served folder",
        read_only.len()
    );
    assert_eq!(
        (Some("note saved"), true),
        (
            next["status"].as_str(),
            noted.contains("the condensed insight")
        ),
        "the first GET after the sweeps: one-time status and the note it saved"
    );
}

#[test]
fn tutorial_does_not_restart_when_existing_progress_cannot_be_looked_up() {
    let dir = TempDir::new().unwrap();
    let root = alix::tutorial::base_dir(dir.path(), "main");
    let ids = tutorial_card_ids();
    let (base, guard) = spawn_tutorial_server(&root, None);
    let first = json_of(&post_json(&base, "/api/tutorial", ""));
    let next = walk_item(&base, &first, "passed");
    assert_eq!(2, tutorial_number(&next, &ids));
    assert_eq!(200, post_json(&base, "/api/walk/leave", "{}").status);
    drop(guard);
    let deck = alix::deck::Deck::load(root.join(alix::tutorial::TUTORIAL_FILE)).unwrap();
    let progress =
        alix::state::UserFiles::new(&root).progress_for(deck.deck_token.as_deref().unwrap());
    let original = std::fs::read(&progress).unwrap();
    let folder = progress.parent().unwrap();
    let permissions = std::fs::metadata(folder).unwrap().permissions();
    let (base, guard) = spawn_tutorial_server(&root, None);
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o400)).unwrap();
    let denied = progress
        .try_exists()
        .is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied);
    let out = denied.then(|| post_json(&base, "/api/tutorial", ""));
    std::fs::set_permissions(folder, permissions).unwrap();
    drop(guard);
    let Some(out) = out else {
        eprintln!("skipped: the runner can search the folder");
        return;
    };
    assert_eq!(original, std::fs::read(progress).unwrap());
    let returned = (out.status == 200).then(|| tutorial_number(&json_of(&out), &ids));
    let (base, guard) = spawn_tutorial_server(&root, None);
    let resumed = tutorial_number(&json_of(&post_json(&base, "/api/tutorial", "")), &ids);
    drop(guard);
    assert_eq!(2, resumed);
    assert_eq!(
        500, out.status,
        "denied lookup returned card {returned:?}, restored access resumed at {resumed}"
    );
}

#[test]
fn a_repeated_query_key_is_refused_only_when_the_route_reads_it() {
    let (base, guard) = spawn_test_server();
    let status =
        |query: &str| http(&base, "GET", &format!("/api/sync/pull?{query}"), &[], &[]).status;
    let single = status("entry=sample.md&tag=one");
    let repeated_entry = status("entry=sample.md&entry=sample.md");
    let repeated_tag = status("entry=sample.md&tag=one&tag=two");
    drop(guard);
    assert_eq!(
        (200, 400, 200),
        (single, repeated_entry, repeated_tag),
        "an unread key once, the read key twice, an unread key twice"
    );
}

#[test]
fn head_does_not_spend_a_preparing_sequence_number() {
    let (base, guard) = spawn_test_server();
    let path = "/api/exam/preparing";
    let get = || {
        let reply = http(&base, "GET", path, &[], &[]);
        serde_json::from_slice::<serde_json::Value>(&reply.body).unwrap()
    };
    let first = get();
    let control = get();
    let head = http(&base, "HEAD", path, &[], &[]);
    let after = get();
    drop(guard);
    let delta = |a: &serde_json::Value, b: &serde_json::Value| {
        b["sequence"].as_u64().unwrap() - a["sequence"].as_u64().unwrap()
    };
    assert_eq!(first["jobs"], control["jobs"]);
    assert_eq!(control["jobs"], after["jobs"]);
    assert_eq!(1, delta(&first, &control));
    assert_eq!(405, head.status, "HEAD on {path}");
    assert_eq!(1, delta(&control, &after), "HEAD returned {}", head.status);
}

#[cfg(unix)]
#[test]
fn head_on_doctor_does_not_launch_a_backend_probe() {
    let _lock = exec_lock();
    let dir = TempDir::new().unwrap();
    let log = dir.path().join("calls");
    let fake = dir.path().join("backend");
    std::fs::write(
        &fake,
        format!("#!/bin/sh\necho \"$1\" >> '{}'\n", log.display()),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (base, guard) = spawn_full_server(Some(&fake));
    std::fs::write(&log, "").unwrap();
    let head = http(&base, "HEAD", "/api/doctor", &[], &[]);
    let during_head = std::fs::read_to_string(&log).unwrap();
    std::fs::write(&log, "").unwrap();
    let get = http(&base, "GET", "/api/doctor", &[], &[]);
    let during_get = std::fs::read_to_string(&log).unwrap();
    drop(guard);
    drop(dir);
    assert_eq!(405, head.status, "HEAD on /api/doctor");
    assert_eq!(200, get.status);
    assert_eq!("--version\n", during_get);
    assert_eq!("", during_head, "HEAD returned {}", head.status);
}

#[test]
fn head_during_a_temporary_exam_file_problem_cannot_break_the_next_pickup() {
    let _lock = exec_lock();
    let mut results = Vec::new();
    for route in [None, Some(EXAM_DESK), Some(EXAM_CARRIED)] {
        let model = ExamModel::new();
        let (base, guard) = exam_desk_server(&model);
        let id = drive_generation_desk(&base, &model, GenerationState::Generating, "setup");
        let file = exam_file(guard.dir());
        model.release();
        let started = Instant::now();
        while !file.is_file() && started.elapsed() < HANG_BUDGET {
            thread::yield_now();
        }
        let saved = file.with_extension("saved");
        std::fs::rename(&file, &saved).unwrap();
        let partial = std::fs::File::create(&file).unwrap();
        let epoch = std::time::SystemTime::UNIX_EPOCH;
        partial
            .set_times(std::fs::FileTimes::new().set_accessed(epoch))
            .unwrap();
        if let Some(route) = route {
            let path = if route == EXAM_CARRIED {
                format!("{route}?sitting={id}")
            } else {
                route.to_string()
            };
            for _ in 0..100 {
                let head = http(&base, "HEAD", &path, &[], &[]);
                if head.status == 405 || partial.metadata().unwrap().accessed().unwrap() != epoch {
                    break;
                }
            }
        }
        drop(partial);
        std::fs::rename(&saved, &file).unwrap();
        let kept = alix::exam_carried::CarriedExam::load(&file)
            .unwrap()
            .unwrap();
        let poll = settled_generation(&base);
        let pickup = carried_of(&base, &id);
        drop(guard);
        drop(model);
        assert_eq!(id, kept.sitting);
        results.push((
            route,
            poll["phase"].clone(),
            poll["error"].clone(),
            pickup.status,
        ));
    }
    assert!(results.iter().all(|r| r.3 == 200), "{results:#?}");
}
