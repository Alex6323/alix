use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use super::*;
#[cfg(unix)]
use crate::cite::CitationRoots;
use crate::{
    answer::{Input, Mode, mode_name},
    ask::{self, Reply},
    augment::AugmentCache,
    cache::DeckCache,
    card::{Card, CardImage, Note},
    choice,
    config::{AskConfig, ReviewConfig},
    deck::Deck,
    depth::Depth,
    picker,
    recent::RecentDecks,
    render::ContentUnit,
    scheduler::{Fsrs, Grade},
    session::{CardTier, Cell, Session, now_ms},
    store::Store,
    trace::{Delta, TraceSession},
};

const TEST_TOKEN: &str = "0123456789abcdef0123456789abcdef";

#[test]
fn pulled_revision_header_accepts_only_the_canonical_advancable_grammar() {
    assert_eq!(Some(None), parse_pulled_revision(Some("none")));
    assert_eq!(Some(Some(0)), parse_pulled_revision(Some("0")));
    assert_eq!(Some(Some(17)), parse_pulled_revision(Some("17")));
    for invalid in [
        None,
        Some(""),
        Some("00"),
        Some("+1"),
        Some("-1"),
        Some(" 1"),
        Some("1 "),
        Some("18446744073709551615"),
        Some("18446744073709551616"),
    ] {
        assert_eq!(
            None,
            parse_pulled_revision(invalid),
            "invalid header {invalid:?}"
        );
    }
}

#[test]
fn sync_pull_archive_file_is_deleted_when_its_response_lease_ends() {
    let dir = tempfile::tempdir().unwrap();
    let deck = dir.path().join("sample.md");
    std::fs::write(
        &deck,
        "---\nformat-version: 1\nid: deck-pulllease\n---\n## q\na\n<!-- id: card-pulllease -->\n",
    )
    .unwrap();
    let catalog = crate::sync::SyncCatalog::load(
        dir.path(),
        &crate::recent::RecentDecks::load(dir.path().join(".alix/recent.json")),
        &mut crate::cache::DeckCache::default(),
    )
    .unwrap();
    let snapshot = SyncSnapshot {
        root: SyncRootSnapshot {
            path: dir.path().to_path_buf(),
            root_id: "root-00000000000000000000000000".to_string(),
            profile: "test".to_string(),
        },
        catalog,
    };

    let archive = build_sync_pull_archive(&snapshot, "sample.md").unwrap();
    let path = archive.path.clone();
    let temp = path.parent().unwrap().to_path_buf();
    let body = PullArchiveBody::new(archive.file, archive.length, archive.temp);
    assert!(
        path.is_file(),
        "the response lease owns an open archive file"
    );

    drop(body);

    assert!(
        !path.exists(),
        "the archive file is removed after the lease"
    );
    assert!(
        !temp.exists(),
        "the staging directory is removed after the lease"
    );
}

#[test]
fn sync_push_handler_commits_once_on_the_study_owner_thread() {
    use std::io::{Read, Write};

    let dir = tempfile::tempdir().unwrap();
    let deck_id = "deck-handlerowner";
    let deck = dir.path().join("deck.md");
    std::fs::write(
        &deck,
        "---\nformat-version: 1\nid: deck-handlerowner\n---\n## q\na\n<!-- id: card-handlerowner -->\n",
    )
    .unwrap();
    let root_id = crate::sync::root_id(dir.path()).unwrap();
    let store = crate::state::open_aggregate_store(dir.path()).unwrap();
    let recent = RecentDecks::load(dir.path().join(".alix/recent.json"));
    let listener = crate::serve::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let address = listener.local_addr();
    let opts = test_options(dir.path(), address);
    let stop = listener.stop_handle();
    let decks_root = dir.path().to_path_buf();
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let serve_thread = std::thread::spawn(move || {
        let _ = done_tx.send(run_review(store, recent, decks_root, listener, opts));
    });
    let body = br#"{"version":1,"deck_id":"deck-handlerowner","subject":"deck.md","revision":0,"cards":{},"writer":{"device":"phone","at_ms":7}}"#;
    let _ = study::take_sync_owner_threads(deck_id);
    let _ = crate::store::take_sync_commit_threads(deck_id);
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    write!(
        stream,
        "POST /api/sync/push?deck={deck_id} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {TEST_TOKEN}\r\nX-Alix-Root: {root_id}\r\nX-Alix-Pulled-Revision: none\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .unwrap();
    stream.write_all(body).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 200"), "response: {response}");

    let owners = study::take_sync_owner_threads(deck_id);
    assert_eq!(
        1,
        owners.len(),
        "the real route must dispatch exactly one command to the Study owner"
    );
    assert_eq!(
        owners,
        crate::store::take_sync_commit_threads(deck_id),
        "the real route's exact progress commit must run on its Study owner thread"
    );

    stop.stop();
    done_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("run_review must finish after the server is stopped")
        .expect("run_review shutdown must succeed");
    serve_thread
        .join()
        .expect("run_review thread must not panic");
}

/// A panicked owner must drain an idle server by itself: the trip stops the
/// server directly instead of waiting for a next request to notice the flag.
#[test]
fn a_panicked_owner_trips_the_failure_and_stops_an_idle_server() {
    let listener = crate::serve::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let failure = OwnerFailure::new(listener.stop_handle());

    let owner = supervised(failure.clone(), || panic!("injected owner failure"));
    assert!(owner.join().is_err(), "the panic must propagate to join");
    assert!(failure.tripped());
    assert!(
        listener.stop_handle().is_stopped(),
        "the trip stops the server"
    );
}

#[test]
fn law_review_server_lives_until_it_is_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let store_path = dir.path().join("progress.json");
    let store = Store::open(&store_path).unwrap();
    let recent = RecentDecks::load(dir.path().join("recent.json"));
    let decks_root = dir.path().to_path_buf();
    let listener = crate::serve::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let port = listener.local_addr().port();
    let config = crate::config::Config::default();
    let audience = config.serve.audience;
    let opts = ReviewOptions {
        keys: config.keys,
        picker: config.picker,
        browse: config.browse,
        exam: config.exam,
        ai: config.ai,
        generate: config.generate,
        audience,
        auth: TEST_TOKEN.to_string(),
        profile: "test".to_string(),
        config_files: vec![],
        log_path: Some(std::path::PathBuf::from("/state/alix-test.log")),
        pair: PairInfo {
            url: format!("http://127.0.0.1:{port}"),
            lan: false,
        },
        tutorial_base: None,
        cfg: assemble::AssembleConfig {
            review: config.review,
            ask: config.ask,
            pacing: assemble::Pacing {
                max_session: 10,
                new_cards_percent: 30,
            },
            instance_store: Some(store_path),
            profile: Some("test".to_string()),
        },
    };

    let stop = listener.stop_handle();
    let (tx, rx) = std::sync::mpsc::channel();
    let handle = std::thread::spawn(move || {
        let _ = tx.send(run_review(store, recent, decks_root, listener, opts));
    });

    assert!(
        matches!(
            rx.recv_timeout(std::time::Duration::from_millis(200)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        ),
        "run_review returned before the server was asked to stop"
    );

    stop.stop();
    rx.recv_timeout(std::time::Duration::from_secs(5))
        .expect("run_review must finish after the server is stopped")
        .expect("run_review shutdown must succeed");
    handle.join().expect("run_review thread must not panic");
}

fn write_initialized(path: &Path, text: &str) {
    let id = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("deck")
        .replace('-', "");
    std::fs::write(
        path,
        format!("---\nformat-version: 1\nid: \"deck-{id}\"\n---\n{text}"),
    )
    .unwrap();
}

#[test]
fn an_origin_is_the_servers_own_only_when_its_authority_equals_the_host() {
    let rows: [(Option<&str>, Option<&str>, bool); 13] = [
        (None, Some("127.0.0.1:7777"), true),
        (None, None, true),
        (Some("http://127.0.0.1:7777"), Some("127.0.0.1:7777"), true),
        (Some("https://alix.example"), Some("alix.example"), true),
        (
            Some("http://Desk.Local:7777"),
            Some("desk.local:7777"),
            true,
        ),
        (Some("http://127.0.0.1:7777"), None, false),
        (Some("https://example.org"), Some("127.0.0.1:7777"), false),
        (Some("http://127.0.0.1:7778"), Some("127.0.0.1:7777"), false),
        (Some("http://127.0.0.1"), Some("127.0.0.1:7777"), false),
        (
            Some("http://127.0.0.1:7777/"),
            Some("127.0.0.1:7777"),
            false,
        ),
        (Some("null"), Some("127.0.0.1:7777"), false),
        (Some("127.0.0.1:7777"), Some("127.0.0.1:7777"), false),
        (Some("ftp://127.0.0.1:7777"), Some("127.0.0.1:7777"), false),
    ];
    for (origin, host, own) in rows {
        assert_eq!(
            own,
            is_same_origin(origin, host),
            "Origin {origin:?} against Host {host:?}"
        );
    }
}

#[test]
fn tutor_url_source_context_requires_a_fetch_capable_grant() {
    assert!(can_fetch_url_sources(&AskConfig::default()));

    let no_fetch = AskConfig {
        allowed_tools: Vec::new(),
        ..AskConfig::default()
    };
    assert!(!can_fetch_url_sources(&no_fetch));

    let codex = AskConfig {
        backend: crate::config::BackendKind::Codex,
        ..AskConfig::default()
    };
    assert!(!can_fetch_url_sources(&codex));
}

#[test]
fn token_guards_only_the_api() {
    let t = "secret";
    assert!(is_authorized("/", None, t));
    assert!(is_authorized("/img/deadbeef", None, t));
    assert!(is_authorized("/theme.css", None, t));
    assert!(is_authorized("/review.css", None, t));
    assert!(is_authorized("/review.js", None, t));
    assert!(!is_authorized("/api/decks", None, t));
    assert!(!is_authorized("/api/decks", Some("Bearer wrong"), t));
    assert!(is_authorized("/api/decks", Some("Bearer secret"), t));
    assert!(!is_authorized("/api/decks", Some("secret"), t));
}

#[test]
fn constant_time_token_equality_rejects_every_same_length_difference() {
    let cases: &[(&[u8], &[u8], bool)] = &[
        (b"", b"", true),
        (b"same", b"same", true),
        (b"same", b"sand", false),
        (b"\0\0", b"\x01\x01", false),
        (b"short", b"longer", false),
    ];

    for &(left, right, expected) in cases {
        assert_eq!(
            expected,
            ct_eq(left, right),
            "left={left:?}, right={right:?}"
        );
    }
}

#[test]
fn an_image_key_is_sixteen_lowercase_hex_and_changes_with_the_secret_and_the_path() {
    let launch = ImageKeys::from_secret([1; 16]);
    let next_launch = ImageKeys::from_secret([2; 16]);
    let picture = Path::new("/decks/pixel.png");

    let key = launch.key(picture);
    assert_eq!(16, key.len(), "{key}");
    assert!(
        key.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "{key}"
    );
    assert_eq!(key, launch.key(picture), "one launch, one key");
    assert_ne!(key, next_launch.key(picture), "another secret, another key");
    assert_ne!(
        key,
        launch.key(Path::new("/decks/other.png")),
        "another path, another key"
    );
    assert_eq!(format!("/img/{key}"), launch.address(picture));
}

#[test]
fn icon_field_registers_an_svg_and_flags_it() {
    let mut icons = HashMap::new();
    let (url, is_svg) = icon_field(
        Some(Path::new("/ws/assets/icon.svg")),
        &ImageKeys::from_secret([0; 16]),
        &mut icons,
    );
    let url = url.unwrap();
    assert!(url.starts_with("/img/"));
    assert!(is_svg);
    assert_eq!(icons.len(), 1);
    assert!(icons.values().any(|p| p.ends_with("assets/icon.svg")));

    let (none, flag) = icon_field(None, &ImageKeys::from_secret([0; 16]), &mut icons);
    assert!(none.is_none() && !flag);
    assert_eq!(icons.len(), 1);
}

#[test]
fn a_non_ascii_deck_name_yields_an_ascii_download_filename() {
    let name = download_filename("mövenpick-decks.zip");
    assert!(name.is_ascii());
    assert!(name.ends_with(".zip"));
}

#[test]
fn a_fully_non_ascii_name_falls_back_to_a_generic_filename() {
    assert_eq!(download_filename("日本語.zip"), "decks.zip");
}

#[test]
fn quotes_and_backslashes_are_stripped_from_download_filenames() {
    let name = download_filename("weird\"na\\me.zip");
    assert!(!name.contains('"'));
    assert!(!name.contains('\\'));
}

#[test]
fn each_forbidden_download_filename_character_is_removed_independently() {
    for (input, expected) in [
        ("quo\"te.zip", "quote.zip"),
        ("back\\slash.zip", "backslash.zip"),
        ("line\nbreak.zip", "linebreak.zip"),
    ] {
        assert_eq!(expected, download_filename(input), "input={input:?}");
    }
}

#[test]
fn an_uppercase_md_extension_is_lowered_before_placing() {
    let name = "FILE.MD";
    let lower = name.to_ascii_lowercase();
    assert_eq!(normalize_md_extension(name, &lower), "FILE.md");
}

#[test]
fn a_lowercase_md_extension_passes_through_unchanged() {
    let name = "deck.md";
    let lower = name.to_ascii_lowercase();
    assert_eq!(normalize_md_extension(name, &lower), "deck.md");
}

#[test]
fn a_tsv_name_is_left_untouched_by_the_md_normalizer() {
    let name = "EXPORT.TSV";
    let lower = name.to_ascii_lowercase();
    assert_eq!(normalize_md_extension(name, &lower), "EXPORT.TSV");
}

#[test]
fn card_dto_structures_the_note() {
    let note = "Intro here.\n```\nfn main() {}\n```";
    let card = Card::plain(
        Arc::from("s.md"),
        "the front".to_string(),
        vec!["the back".to_string()],
        vec![Note::plain(note.to_string())],
        1,
    );
    let dto = card_dto(
        &ImageKeys::from_secret([0; 16]).without_card(),
        (&card).into(),
        card.id(),
    );

    assert_eq!(dto.front, "the front");
    assert_eq!(dto.back, vec!["the back".to_string()]);
    assert_eq!(dto.note.len(), 1, "one blockquote is one note");
    assert_eq!(dto.note[0].units.len(), 2);
    match &dto.note[0].units[0] {
        ContentUnit::Sentence { text, .. } => assert_eq!(text, "Intro here."),
        other => panic!("expected a sentence, got {other:?}"),
    }
    match &dto.note[0].units[1] {
        ContentUnit::Code { lines } => assert_eq!(lines, &vec!["fn main() {}".to_string()]),
        other => panic!("expected a code block, got {other:?}"),
    }
}

#[test]
fn parser_note_origins_and_multi_note_order_reach_the_wire() {
    let table = crate::parser::parse(
        "table.md",
        "| front | back | note |\n|---|---|---|\n| q | a | table body |\n<!-- cards -->\n",
    )
    .expect("the table parses");
    let alert = crate::parser::parse("alert.md", "## q\na\n> [!WARNING]\n> alert body\n")
        .expect("the alert card parses");

    let table_dto = card_dto(
        &ImageKeys::from_secret([0; 16]).without_card(),
        (&table.cards[0]).into(),
        table.cards[0].id(),
    );
    assert_eq!(
        crate::card::Badge::Note,
        table_dto.note[0].badge,
        "a table note is a plain NOTE"
    );

    let mut card = alert.cards[0].clone();
    card.notes.push(Note::plain("personal body".to_string()));
    let dto = card_dto(
        &ImageKeys::from_secret([0; 16]).without_card(),
        (&card).into(),
        card.id(),
    );
    assert_eq!(2, dto.note.len(), "each source becomes its own wire note");
    assert_eq!(crate::card::Badge::Warning, dto.note[0].badge);
    assert_eq!(crate::card::Badge::Note, dto.note[1].badge);
    let bodies = dto
        .note
        .iter()
        .map(|note| match note.units.as_slice() {
            [ContentUnit::Sentence { text, .. }] => text.as_str(),
            other => panic!("expected one sentence, got {other:?}"),
        })
        .collect::<Vec<_>>();
    assert_eq!(["alert body", "personal body"], bodies.as_slice());
}

#[test]
fn card_dto_exposes_image_urls_and_registry_matches() {
    let mut card = Card::plain(
        Arc::from("s.md"),
        "q".to_string(),
        vec!["a".to_string()],
        Vec::new(),
        1,
    );
    card.images = vec![CardImage {
        src: PathBuf::from("/imgs/moon.png"),
        alt: None,
        regions: Vec::new(),
        crop: None,
    }];
    card.images_back = vec![CardImage {
        src: PathBuf::from("/imgs/tab.png"),
        alt: None,
        regions: Vec::new(),
        crop: None,
    }];

    let dto = card_dto(
        &ImageKeys::from_secret([0; 16]).without_card(),
        (&card).into(),
        card.id(),
    );
    let img = &dto.images.first().expect("front image url").src;
    let img_back = &dto.images_back.first().expect("back image url").src;
    assert!(img.starts_with("/img/"));
    assert!(img_back.starts_with("/img/") && img_back != img);

    let images = collect_images(
        &ImageKeys::from_secret([0; 16]),
        std::slice::from_ref(&card),
    );
    assert_eq!(
        images.get(img.strip_prefix("/img/").unwrap()),
        Some(&PathBuf::from("/imgs/moon.png"))
    );
    assert_eq!(
        images.get(img_back.strip_prefix("/img/").unwrap()),
        Some(&PathBuf::from("/imgs/tab.png"))
    );
}

#[test]
fn plain_card_has_no_image_urls() {
    let card = Card::plain(
        Arc::from("s.md"),
        "q".to_string(),
        vec!["a".to_string()],
        Vec::new(),
        1,
    );
    let dto = card_dto(
        &ImageKeys::from_secret([0; 16]).without_card(),
        (&card).into(),
        card.id(),
    );
    assert!(dto.images.is_empty() && dto.images_back.is_empty());
    assert!(
        collect_images(
            &ImageKeys::from_secret([0; 16]),
            std::slice::from_ref(&card)
        )
        .is_empty()
    );
}

#[test]
fn content_type_by_extension() {
    for (path, expected) in [
        ("a.png", "image/png"),
        ("a.JPG", "image/jpeg"),
        ("a.jpeg", "image/jpeg"),
        ("a.gif", "image/gif"),
        ("a.WEBP", "image/webp"),
        ("a.svg", "image/svg+xml"),
        ("a.bin", "application/octet-stream"),
    ] {
        assert_eq!(expected, content_type(Path::new(path)), "path={path}");
    }
}

#[test]
fn fonts_route_serves_woff2() {
    for name in [
        "ibm-plex-sans-400.woff2",
        "ibm-plex-sans-500.woff2",
        "ibm-plex-sans-600.woff2",
        "ibm-plex-sans-700.woff2",
        "ibm-plex-mono-400.woff2",
        "ibm-plex-mono-500.woff2",
        "ibm-plex-mono-600.woff2",
        "ibm-plex-mono-700.woff2",
        "baloo2-400.woff2",
        "baloo2-500.woff2",
        "baloo2-600.woff2",
        "baloo2-700.woff2",
        "baloo2-800.woff2",
    ] {
        let bytes = font_bytes(name).unwrap_or_else(|| panic!("{name} should resolve"));
        assert!(!bytes.is_empty());
        assert_eq!(&bytes[0..4], b"wOF2", "{name} is not a woff2 file");
    }
    assert!(font_bytes("nope.woff2").is_none());
    assert!(font_bytes("ibm-plex-sans-400.woff").is_none());
}

#[test]
fn app_page_dispatches_the_kids_page_for_kids_and_review_for_adult() {
    assert_ne!(app_page(Audience::Adult), app_page(Audience::Kids));
    assert!(app_page(Audience::Adult).contains("<title>alix</title>"));
    assert!(app_page(Audience::Adult).contains("href=\"/review.css\""));
    assert!(app_page(Audience::Adult).contains("src=\"/review.js\""));
    assert!(!app_page(Audience::Adult).contains("<style>"));
    let kids = app_page(Audience::Kids);
    assert!(kids.contains("alix kids"));
    assert!(kids.contains("href=\"/kids.css\""));
    assert!(kids.contains("src=\"/kids.js\""));
    assert!(!kids.contains("<style>"));
    assert!(!kids.contains("<script>"));
}

#[test]
fn adult_asset_manifest_matches_the_exact_composition_order() {
    let manifest: serde_json::Value = serde_json::from_str(REVIEW_ASSET_MANIFEST).unwrap();
    assert_eq!(
        REVIEW_CSS_SOURCES,
        &[
            "shell.css",
            "dom.css",
            "sheets.css",
            "study.css",
            "picker.css",
            "tutor.css",
            "exam.css",
            "augment.css",
            "trace.css",
        ]
    );
    assert_eq!(serde_json::json!(REVIEW_CSS_SOURCES), manifest["css"]);
    assert_eq!(serde_json::json!(REVIEW_JS_SOURCES), manifest["javascript"]);
    assert_eq!(Some(&"app.js"), REVIEW_JS_SOURCES.last());

    let (css, css_type) = web_asset("/review.css").unwrap();
    assert_eq!("text/css; charset=utf-8", css_type);
    assert!(css.contains(":root"));
    let (javascript, javascript_type) = web_asset("/review.js").unwrap();
    assert_eq!("application/javascript; charset=utf-8", javascript_type);
    assert!(javascript.contains("boot()"));

    for path in [
        "/review/shell.css",
        "/review/app.js",
        "/review.css/extra",
        "/review.js/extra",
    ] {
        assert!(web_asset(path).is_none(), "path: {path}");
    }
}

#[test]
fn kids_asset_manifest_matches_the_exact_composition_order() {
    let manifest: serde_json::Value = serde_json::from_str(KIDS_ASSET_MANIFEST).unwrap();
    assert_eq!(
        KIDS_CSS_SOURCES,
        &[
            "shell.css",
            "dom.css",
            "picker.css",
            "study.css",
            "tutor.css",
            "settings.css",
        ]
    );
    assert_eq!(
        KIDS_JS_SOURCES,
        &[
            "api.js",
            "model.js",
            "dom.js",
            "theme.js",
            "picker.js",
            "study.js",
            "tutor.js",
            "settings.js",
            "app.js",
        ]
    );
    assert_eq!(serde_json::json!(KIDS_CSS_SOURCES), manifest["css"]);
    assert_eq!(serde_json::json!(KIDS_JS_SOURCES), manifest["javascript"]);
    assert_eq!(Some(&"app.js"), KIDS_JS_SOURCES.last());

    let (css, css_type) = web_asset("/kids.css").unwrap();
    assert_eq!("text/css; charset=utf-8", css_type);
    assert!(css.contains(":root"));
    let (javascript, javascript_type) = web_asset("/kids.js").unwrap();
    assert_eq!("application/javascript; charset=utf-8", javascript_type);
    assert!(javascript.contains("createKidsPicker"));

    for path in [
        "/kids/shell.css",
        "/kids/app.js",
        "/kids.css/extra",
        "/kids.js/extra",
    ] {
        assert!(web_asset(path).is_none(), "path: {path}");
    }
}

#[test]
fn resolve_row_resolves_a_unique_bare_deck_name() {
    let dir = tempfile::tempdir().unwrap();
    write_initialized(&dir.path().join("solo.md"), "## f\nb\n");
    let recent = RecentDecks::load(dir.path().join("recent.json"));

    assert_eq!(
        Resolved::One(dir.path().join("solo.md")),
        resolve_row("solo.md", dir.path(), &recent, &mut DeckCache::default())
    );
}

#[test]
fn resolve_row_resolves_an_unknown_name_to_unknown() {
    let dir = tempfile::tempdir().unwrap();
    let recent = RecentDecks::load(dir.path().join("recent.json"));

    assert_eq!(
        Resolved::Unknown,
        resolve_row(
            "../etc/passwd",
            dir.path(),
            &recent,
            &mut DeckCache::default()
        )
    );
}

#[test]
fn resolve_row_resolves_a_workspace_row_to_many_with_every_member_file() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("english");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    write_initialized(&ws.join("decks/a.md"), "## a\nb\n");
    write_initialized(&ws.join("decks/b.md"), "## c\nd\n");
    std::fs::write(ws.join(crate::workspace::MANIFEST), "title = \"English\"\n").unwrap();
    let recent = RecentDecks::load(dir.path().join("recent.json"));

    assert_eq!(
        Resolved::Many {
            dir: ws.clone(),
            files: vec![ws.join("decks/a.md"), ws.join("decks/b.md")],
        },
        resolve_row("english", dir.path(), &recent, &mut DeckCache::default())
    );
}

#[test]
fn resolve_row_keeps_a_manifest_only_workspace_addressable() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("empty-ws");
    std::fs::create_dir(&ws).unwrap();
    std::fs::write(ws.join(crate::workspace::MANIFEST), "title = \"Empty\"\n").unwrap();
    let recent = RecentDecks::load(dir.path().join("recent.json"));

    let entries = picker::catalog(dir.path(), &recent, &mut DeckCache::default()).unwrap();
    assert_eq!(1, entries.len());
    assert!(entries[0].is_workspace);
    assert!(entries[0].members.is_empty());
    assert_eq!(
        Resolved::One(ws),
        resolve_row("empty-ws", dir.path(), &recent, &mut DeckCache::default())
    );
}

#[test]
fn library_targets_require_real_files_and_manifested_directories_in_every_resolution_shape() {
    let dir = tempfile::tempdir().unwrap();
    let deck = dir.path().join("deck.md");
    std::fs::write(&deck, "deck\n").unwrap();
    assert!(matches!(
        library_target("deck.md".into(), Resolved::One(deck.clone())),
        Some(LibraryTarget::Deck { path, .. }) if path == deck
    ));
    assert!(
        library_target(
            "missing.md".into(),
            Resolved::One(dir.path().join("missing.md"))
        )
        .is_none()
    );

    let plain = dir.path().join("plain");
    std::fs::create_dir(&plain).unwrap();
    assert!(
        library_target("plain".into(), Resolved::One(plain.clone())).is_none(),
        "a directory is not a workspace without its manifest"
    );

    let workspace = dir.path().join("workspace");
    std::fs::create_dir_all(workspace.join(crate::workspace::DECKS)).unwrap();
    std::fs::write(
        workspace.join(crate::workspace::MANIFEST),
        "title = \"Workspace\"\n",
    )
    .unwrap();
    assert!(matches!(
        library_target("workspace".into(), Resolved::One(workspace.clone())),
        Some(LibraryTarget::Workspace { root, members, .. })
            if root == workspace && members.is_empty()
    ));

    let supplied = vec![dir.path().join("supplied.md")];
    assert!(
        library_target(
            "plain-many".into(),
            Resolved::Many {
                dir: plain,
                files: supplied.clone(),
            },
        )
        .is_none(),
        "a many-row is not a workspace without its manifest"
    );
    assert!(matches!(
        library_target(
            "workspace-many".into(),
            Resolved::Many {
                dir: workspace.clone(),
                files: supplied.clone(),
            },
        ),
        Some(LibraryTarget::Workspace { root, members, .. })
            if root == workspace && members == supplied
    ));
}

#[test]
fn resolve_row_rejects_a_bare_name_duplicated_across_two_containers() {
    let dir = tempfile::tempdir().unwrap();
    write_initialized(&dir.path().join("a.md"), "## f\nb\n");
    let elsewhere = tempfile::tempdir().unwrap();
    write_initialized(&elsewhere.path().join("a.md"), "## g\nh\n");
    let mut recent = RecentDecks::load(dir.path().join("recent.json"));
    recent.record(&[elsewhere.path().join("a.md")], 1000);

    assert_eq!(
        Resolved::Ambiguous,
        resolve_row("a.md", dir.path(), &recent, &mut DeckCache::default())
    );
}

#[test]
fn resolve_row_resolves_a_qualified_member_name_even_when_its_bare_workspace_name_is_duplicated() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("english");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    write_initialized(&ws.join("decks/a.md"), "## a\nb\n");
    std::fs::write(ws.join(crate::workspace::MANIFEST), "title = \"English\"\n").unwrap();

    let other_ws = tempfile::tempdir().unwrap();
    let other_english = other_ws.path().join("english");
    std::fs::create_dir_all(other_english.join("decks")).unwrap();
    write_initialized(&other_english.join("decks/z.md"), "## z\ny\n");
    std::fs::write(
        other_english.join(crate::workspace::MANIFEST),
        "title = \"Other English\"\n",
    )
    .unwrap();

    let mut recent = RecentDecks::load(dir.path().join("recent.json"));
    recent.record(&[other_english], 1000);

    assert_eq!(
        Resolved::Ambiguous,
        resolve_row("english", dir.path(), &recent, &mut DeckCache::default())
    );
    assert_eq!(
        Resolved::One(ws.join("decks/a.md")),
        resolve_row(
            "english/a.md",
            dir.path(),
            &recent,
            &mut DeckCache::default()
        )
    );
}

#[test]
fn a_qualified_member_name_duplicated_across_two_same_named_containers_is_ambiguous() {
    // Both qualified keys collide too: must reject, not last-wins (dangerous
    // behind /api/reset's delete-by-path).
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("english");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    write_initialized(&ws.join("decks/a.md"), "## a\nb\n");
    std::fs::write(ws.join(crate::workspace::MANIFEST), "title = \"English\"\n").unwrap();

    let other_ws = tempfile::tempdir().unwrap();
    let other_english = other_ws.path().join("english");
    std::fs::create_dir_all(other_english.join("decks")).unwrap();
    write_initialized(&other_english.join("decks/a.md"), "## z\ny\n");
    std::fs::write(
        other_english.join(crate::workspace::MANIFEST),
        "title = \"Other English\"\n",
    )
    .unwrap();

    let mut recent = RecentDecks::load(dir.path().join("recent.json"));
    recent.record(&[other_english], 1000);

    assert_eq!(
        Resolved::Ambiguous,
        resolve_row("english", dir.path(), &recent, &mut DeckCache::default())
    );
    assert_eq!(
        Resolved::Ambiguous,
        resolve_row(
            "english/a.md",
            dir.path(),
            &recent,
            &mut DeckCache::default()
        )
    );
}

#[test]
fn resolve_row_reuses_a_shared_cache_instead_of_reparsing_on_a_second_call() {
    // A same-length, same-mtime rewrite to garbage carries no card marker
    // (see `parser::is_deck_content`), so a fresh reparse would drop the row;
    // resolving from the shared cache must keep the pre-rewrite answer.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("solo.md");
    write_initialized(&path, "## f\nb\n<!-- id: card-s1 -->\n");
    let recent = RecentDecks::load(dir.path().join("recent.json"));
    let mut cache = DeckCache::default();

    assert_eq!(
        Resolved::One(path.clone()),
        resolve_row("solo.md", dir.path(), &recent, &mut cache)
    );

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

    assert_eq!(
        Resolved::One(path),
        resolve_row("solo.md", dir.path(), &recent, &mut cache),
        "an unchanged (mtime, size) must resolve from the shared cache, not a fresh reparse"
    );
}

#[test]
fn a_drained_job_ignores_further_messages_without_replacing() {
    let dest = tempfile::tempdir().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();

    tx.send(Ok("## f\nb\n".to_string())).unwrap();
    let mut g = Generating {
        rx,
        url: "https://example.com/some-article".to_string(),
        dest: dest.path().to_path_buf(),
        started: Instant::now(),
        outcome: None,
    };

    g.poll();
    assert!(g.outcome.is_some());
    let files_after_poll_1: Vec<_> = std::fs::read_dir(dest.path()).unwrap().collect();
    assert_eq!(1, files_after_poll_1.len());

    tx.send(Ok("## other\nanswer\n".to_string())).unwrap();

    let first_outcome = g.outcome.clone();
    g.poll();
    assert_eq!(first_outcome, g.outcome, "outcome must stay unchanged");
    let files_after_poll_2: Vec<_> = std::fs::read_dir(dest.path()).unwrap().collect();
    assert_eq!(1, files_after_poll_2.len(), "still only one placed file");

    assert!(
        g.rx.try_recv().is_ok(),
        "guard short-circuited before draining the second message"
    );
}

#[test]
fn generation_rejects_invalid_math_before_creating_or_replacing_a_deck() {
    let dest = tempfile::tempdir().unwrap();
    let existing = dest.path().join("some-article.md");
    std::fs::write(&existing, "original bytes\n").unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(Ok("## q\n$\\frac{1$\n".to_string())).unwrap();
    let mut generating = Generating {
        rx,
        url: "https://example.com/some-article".to_string(),
        dest: dest.path().to_path_buf(),
        started: Instant::now(),
        outcome: None,
    };

    generating.poll();

    let outcome = generating.outcome.unwrap().unwrap_err();
    assert!(outcome.contains("invalid LaTeX math"), "{outcome}");
    assert_eq!(
        "original bytes\n",
        std::fs::read_to_string(existing).unwrap()
    );
    assert_eq!(1, std::fs::read_dir(dest.path()).unwrap().count());

    let empty = tempfile::tempdir().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(Ok("## q\n$\\frac{1$\n".to_string())).unwrap();
    let mut generating = Generating {
        rx,
        url: "https://example.com/new-deck".to_string(),
        dest: empty.path().to_path_buf(),
        started: Instant::now(),
        outcome: None,
    };
    generating.poll();
    assert!(generating.outcome.unwrap().is_err());
    assert_eq!(0, std::fs::read_dir(empty.path()).unwrap().count());
}

#[test]
fn generation_still_places_text_that_does_not_parse() {
    let dest = tempfile::tempdir().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(Ok("## missing answer\n".to_string())).unwrap();
    let mut generating = Generating {
        rx,
        url: "https://example.com/draft".to_string(),
        dest: dest.path().to_path_buf(),
        started: Instant::now(),
        outcome: None,
    };

    generating.poll();

    let outcome = generating.outcome.unwrap().unwrap_err();
    assert!(outcome.contains("saved draft.md, but it does not parse yet"));
    assert!(dest.path().join("draft.md").exists());
}

struct EndlessBody;

impl axum::body::HttpBody for EndlessBody {
    type Data = axum::body::Bytes;
    type Error = std::io::Error;

    fn poll_frame(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<http_body::Frame<Self::Data>, Self::Error>>> {
        std::task::Poll::Ready(Some(Ok(http_body::Frame::data(
            axum::body::Bytes::from_static(&[7u8; 4]),
        ))))
    }
}

#[test]
fn the_zip_upload_cap_accepts_the_boundary_and_rejects_one_past_it() {
    const CAP: usize = 8;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let collect = |body: axum::body::Body| runtime.block_on(collect_capped(body, CAP));

    let at_cap = collect(axum::body::Body::from(vec![7u8; CAP]));
    assert_eq!(Some(CAP), at_cap.bytes().map(<[u8]>::len));

    assert!(
        collect(axum::body::Body::from(vec![7u8; CAP + 1]))
            .bytes()
            .is_none()
    );

    assert!(
        collect(axum::body::Body::new(EndlessBody))
            .bytes()
            .is_none(),
        "an endless body is refused once it passes the cap, never read to exhaustion"
    );
}

#[test]
fn resolve_dest_falls_back_to_decks_root_and_rejects_unknown_names() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("english");
    std::fs::create_dir(&ws).unwrap();
    write_initialized(&ws.join("a.md"), "## a\nb\n");
    let recent = RecentDecks::load(dir.path().join("recent.json"));

    assert_eq!(
        resolve_dest(None, dir.path(), &recent, &mut DeckCache::default()),
        Some(dir.path().to_path_buf())
    );
    assert_eq!(
        resolve_dest(Some(""), dir.path(), &recent, &mut DeckCache::default()),
        Some(dir.path().to_path_buf())
    );
    assert_eq!(
        resolve_dest(
            Some("english"),
            dir.path(),
            &recent,
            &mut DeckCache::default()
        ),
        Some(ws.clone())
    );
    assert_eq!(
        resolve_dest(
            Some("no-such-workspace"),
            dir.path(),
            &recent,
            &mut DeckCache::default()
        ),
        None
    );
    assert_eq!(
        resolve_dest(
            Some("../etc"),
            dir.path(),
            &recent,
            &mut DeckCache::default()
        ),
        None
    );
}

#[test]
fn resolve_dest_rejects_a_dir_name_duplicated_across_two_containers() {
    // Same collision class as resolve_row: picking either container silently
    // would be the same bug.
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("english");
    std::fs::create_dir(&ws).unwrap();
    write_initialized(&ws.join("a.md"), "## a\nb\n");
    let elsewhere = tempfile::tempdir().unwrap();
    let other_english = elsewhere.path().join("english");
    std::fs::create_dir(&other_english).unwrap();
    write_initialized(&other_english.join("z.md"), "## z\ny\n");
    let mut recent = RecentDecks::load(dir.path().join("recent.json"));
    recent.record(&[other_english], 1000);

    assert_eq!(
        resolve_dest(
            Some("english"),
            dir.path(),
            &recent,
            &mut DeckCache::default()
        ),
        None
    );
}

#[test]
fn workspace_members_fall_back_to_the_workspaces_own_store_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("animals");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "title = \"Animals\"\n").unwrap();
    write_initialized(
        &ws.join("decks/one.md"),
        "## q1\na1\n<!-- id: card-qa -->\n",
    );

    // Saved to the workspace's own store, with nothing retained in memory: the
    // only way to see it is to open that store from disk.
    let paths = crate::workspace::deck_files(&ws);
    let ws_root = crate::workspace::store_path(&ws);
    let mut ws_store = crate::state::open_stores(&paths, &ws_root).unwrap();
    let now = now_ms();
    let id = Deck::load(ws.join("decks/one.md")).unwrap().cards[0]
        .id()
        .unwrap();
    ws_store.get_or_insert(&id).recognize = Some(crate::store::FsrsState {
        due_ms: now + 30 * 86_400_000,
        ..Default::default()
    });
    ws_store.save().unwrap();

    let recent = RecentDecks::load(dir.path().join("recent.json"));
    // Deliberately a different store that does not cover the workspace root.
    let global_store = Store::open(dir.path().join("global.json")).unwrap();
    let mut icons = HashMap::new();
    let dto = deck_catalog(
        dir.path(),
        &recent,
        &global_store,
        &HashMap::new(),
        true,
        &ImageKeys::from_secret([0; 16]),
        &mut icons,
        ReviewConfig::default(),
        &mut DeckCache::default(),
    )
    .unwrap();

    let animals = dto
        .workspaces
        .iter()
        .find(|w| w.name == "animals")
        .expect("animals workspace row");
    let member = animals.members.first().expect("one member");
    assert_eq!(
        "started", member.state,
        "the workspace's own on-disk store must reach the member row: {member:?}"
    );
    assert!(
        !member.new_cards,
        "without that store the member reads as untouched: {member:?}"
    );
}

#[test]
fn workspace_members_prefer_a_retained_store_over_reopening_from_disk() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("animals");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "title = \"Animals\"\n").unwrap();
    write_initialized(
        &ws.join("decks/one.md"),
        "## q1\na1\n<!-- id: card-qa -->\n",
    );

    // Recognized only in memory, never saved: on-disk the card is untouched.
    // The owner's retained projection is authoritative, so a member built from
    // it must see this; one rebuilt by reopening the store from disk cannot.
    let paths = crate::workspace::deck_files(&ws);
    let ws_root = crate::workspace::store_path(&ws);
    let mut retained_store = crate::state::open_stores(&paths, &ws_root).unwrap();
    let now = now_ms();
    let id = Deck::load(ws.join("decks/one.md")).unwrap().cards[0]
        .id()
        .unwrap();
    retained_store.get_or_insert(&id).recognize = Some(crate::store::FsrsState {
        due_ms: now + 30 * 86_400_000,
        ..Default::default()
    });

    let mut retained: HashMap<PathBuf, Arc<Store>> = HashMap::new();
    retained.insert(ws_root, Arc::new(retained_store));

    let recent = RecentDecks::load(dir.path().join("recent.json"));
    let global_store = Store::open(dir.path().join("global.json")).unwrap();
    let mut icons = HashMap::new();
    let dto = deck_catalog(
        dir.path(),
        &recent,
        &global_store,
        &retained,
        true,
        &ImageKeys::from_secret([0; 16]),
        &mut icons,
        ReviewConfig::default(),
        &mut DeckCache::default(),
    )
    .unwrap();

    let animals = dto
        .workspaces
        .iter()
        .find(|w| w.name == "animals")
        .expect("animals workspace row");
    let member = animals.members.first().expect("one member");
    assert_eq!(
        "started", member.state,
        "the owner's unflushed recognition must reach the member row: {member:?}"
    );
    assert!(
        !member.new_cards,
        "reopening the store from disk would miss the unsaved entry: {member:?}"
    );
}

#[test]
fn a_members_unreadable_document_reds_out_that_member_row_alone() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("animals");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "title = \"Animals\"\n").unwrap();
    write_initialized(
        &ws.join("decks/one.md"),
        "## q1\na1\n<!-- id: card-qa -->\n",
    );
    write_initialized(
        &ws.join("decks/two.md"),
        "## q2\na2\n<!-- id: card-qb -->\n",
    );
    let progress = crate::state::UserFiles::new(crate::workspace::store_path(&ws)).progress();
    std::fs::create_dir_all(&progress).unwrap();
    std::fs::write(progress.join("deck-two.json"), "{ corrupt").unwrap();

    // No projection covers the workspace and nothing is retained, so the
    // catalog's own ad-hoc workspace open must carry the damage per member.
    let global_store = Store::open(dir.path().join("global.json")).unwrap();
    let recent = RecentDecks::load(dir.path().join("recent.json"));
    let mut icons = HashMap::new();
    let dto = deck_catalog(
        dir.path(),
        &recent,
        &global_store,
        &HashMap::new(),
        true,
        &ImageKeys::from_secret([0; 16]),
        &mut icons,
        ReviewConfig::default(),
        &mut DeckCache::default(),
    )
    .unwrap();

    let animals = dto
        .workspaces
        .iter()
        .find(|w| w.name == "animals")
        .expect("animals workspace row");
    let member = |name: &str| {
        animals
            .members
            .iter()
            .find(|m| m.name.ends_with(name))
            .unwrap_or_else(|| panic!("{name} member row: {animals:?}"))
    };
    let two = member("two.md");
    assert_eq!("error", two.state, "member: {two:?}");
    assert_eq!(
        Some("progress for this deck cannot be read; run alix doctor".to_string()),
        two.meta,
        "member: {two:?}"
    );
    assert!(!two.reviewable, "member: {two:?}");
    let one = member("one.md");
    assert_ne!(
        "error", one.state,
        "the sibling member must not red out: {one:?}"
    );
}

/// Split member stores must not re-lock a passed dependency: the active
/// owner is authoritative for the document it holds, so a dependent member
/// evaluates its prerequisite's mastery against the owner's projection even
/// while sibling rows read the workspace store from disk.
#[test]
fn a_dependent_member_reads_its_prerequisites_active_owner_projection() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("animals");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "title = \"Animals\"\n").unwrap();
    std::fs::write(
        ws.join("decks/base.md"),
        "---\nformat-version: 1\nid: \"deck-base\"\n---\n## q1\na1\n<!-- id: card-qa -->\n",
    )
    .unwrap();
    crate::sources::testkit::sourced(ws.join("decks/base.md"));
    std::fs::write(
        ws.join("decks/advanced.md"),
        "---\nformat-version: 1\nid: \"deck-adv\"\nrequires: base\n---\n## q2\na2\n<!-- id: card-qb -->\n",
    )
    .unwrap();

    // The owner holds base.md's document with an unsaved mastered verdict:
    // disk stays older on purpose (the failed-save retry contract).
    let mut owner = crate::state::open_store(
        &ws.join("decks/base.md"),
        &crate::workspace::store_path(&ws),
    )
    .unwrap();
    owner.record_full_marks(
        &crate::deck::Deck::load(ws.join("decks/base.md")).unwrap(),
        now_ms(),
    );

    let recent = RecentDecks::load(dir.path().join("recent.json"));
    let dto = deck_catalog(
        dir.path(),
        &recent,
        &owner,
        &HashMap::new(),
        true,
        &ImageKeys::from_secret([0; 16]),
        &mut HashMap::new(),
        ReviewConfig::default(),
        &mut DeckCache::default(),
    )
    .unwrap();

    let animals = dto
        .workspaces
        .iter()
        .find(|row| row.name == "animals")
        .expect("animals workspace row");
    let advanced = animals
        .members
        .iter()
        .find(|member| member.name.ends_with("advanced.md"))
        .unwrap_or_else(|| panic!("advanced member row: {animals:?}"));
    assert!(
        !advanced.locked,
        "the prerequisite's owner-held mastery must unlock its dependent: {advanced:?}"
    );
    assert!(
        advanced.examable_now == advanced.examable,
        "an unlocked dependent's exam follows examable: {advanced:?}"
    );
    let base = animals
        .members
        .iter()
        .find(|member| member.name.ends_with("base.md"))
        .unwrap_or_else(|| panic!("base member row: {animals:?}"));
    assert!(
        base.mastered,
        "the owner's unsaved verdict must reach the prerequisite's own row: {base:?}"
    );
}

#[test]
fn a_foreign_workspace_with_a_damaged_progress_root_reds_every_member() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("animals");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "title = \"Animals\"\n").unwrap();
    write_initialized(
        &ws.join("decks/one.md"),
        "## q1\na1\n<!-- id: card-qa -->\n",
    );
    write_initialized(
        &ws.join("decks/two.md"),
        "## q2\na2\n<!-- id: card-qb -->\n",
    );
    let store_root = crate::workspace::store_path(&ws);
    std::fs::create_dir_all(&store_root).unwrap();
    let progress = crate::state::UserFiles::new(&store_root).progress();
    std::fs::create_dir_all(progress.parent().unwrap()).unwrap();
    std::fs::write(progress, "not a directory").unwrap();

    let global_store = Store::open(dir.path().join("global.json")).unwrap();
    let recent = RecentDecks::load(dir.path().join("recent.json"));
    let dto = deck_catalog(
        dir.path(),
        &recent,
        &global_store,
        &HashMap::new(),
        true,
        &ImageKeys::from_secret([0; 16]),
        &mut HashMap::new(),
        ReviewConfig::default(),
        &mut DeckCache::default(),
    )
    .unwrap();

    let animals = dto
        .workspaces
        .iter()
        .find(|row| row.name == "animals")
        .expect("animals workspace row");
    assert_eq!(2, animals.members.len());
    assert!(
        animals
            .members
            .iter()
            .all(|member| member.state == "error" && !member.reviewable),
        "whole-root damage must red every affected member: {animals:#?}"
    );
}

#[test]
fn a_group_row_aggregates_member_reviewability_instead_of_hardcoding_true() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("animals");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "title = \"Animals\"\n").unwrap();
    write_initialized(
        &ws.join("decks/one.md"),
        "## q1\na1\n<!-- id: card-qa -->\n",
    );
    write_initialized(
        &ws.join("decks/two.md"),
        "## q2\na2\n<!-- id: card-qb -->\n",
    );

    let paths = crate::workspace::deck_files(&ws);
    let mut ws_store =
        crate::state::open_stores(&paths, &crate::workspace::store_path(&ws)).unwrap();
    let now = now_ms();
    for name in ["one.md", "two.md"] {
        let deck = Deck::load(ws.join("decks").join(name)).unwrap();
        let id = deck.cards[0].id().unwrap();
        let future = crate::store::FsrsState {
            state: 2,
            scheduled_days: 30,
            due_ms: now + 30 * 86_400_000,
            ..Default::default()
        };
        let entry = ws_store.get_or_insert(&id);
        entry.recognize = Some(future);
        entry.recall = Some(future);
        entry.reconstruct = Some(future);
    }
    let one_token = Deck::load(ws.join("decks/one.md"))
        .unwrap()
        .deck_token
        .unwrap();
    ws_store.set_last_launch(&one_token, crate::depth::Launch::Reconstruct);
    ws_store.save().unwrap();

    let recent = RecentDecks::load(dir.path().join("recent.json"));
    // Irrelevant to a workspace group row: workspace_members always reads the
    // workspace's own store from disk, never this one.
    let global_store = Store::open(dir.path().join("global.json")).unwrap();
    let mut icons = HashMap::new();
    let dto = deck_catalog(
        dir.path(),
        &recent,
        &global_store,
        &HashMap::new(),
        true,
        &ImageKeys::from_secret([0; 16]),
        &mut icons,
        ReviewConfig::default(),
        &mut DeckCache::default(),
    )
    .unwrap();

    let animals = dto
        .workspaces
        .iter()
        .find(|w| w.name == "animals")
        .expect("animals workspace row");
    assert!(!animals.selectable, "row: {animals:?}");
    assert!(!animals.reviewable, "row: {animals:?}");
    assert!(!animals.reviewable_recognize, "row: {animals:?}");
    assert!(!animals.reviewable_recall, "row: {animals:?}");
    assert!(!animals.reviewable_reconstruct, "row: {animals:?}");
    assert_eq!(2, animals.members.len(), "row: {animals:?}");
    for m in &animals.members {
        assert!(m.selectable, "member {} should stay selectable", m.name);
    }
    let one = animals
        .members
        .iter()
        .find(|m| m.name.contains("one"))
        .expect("member one");
    assert_eq!(
        "reconstruct", one.last_launch,
        "a member row reads the workspace store's recorded depth, not the default"
    );
    let two = animals
        .members
        .iter()
        .find(|m| m.name.contains("two"))
        .expect("member two");
    assert_eq!(
        "recall", two.last_launch,
        "no recorded depth and nothing recognizable falls to the recall default"
    );
}

#[test]
fn a_plain_folders_member_badge_reads_the_served_instance_store() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("letters");
    std::fs::create_dir(&folder).unwrap();
    write_initialized(&folder.join("a.md"), "## q\na\n<!-- id: card-qa -->\n");

    let mut instance_store = Store::open(dir.path().join("instance.json")).unwrap();
    let deck = Deck::load(folder.join("a.md")).unwrap();
    let id = deck.cards[0].id().unwrap();
    let now = now_ms();
    let future = crate::store::FsrsState {
        state: 2,
        scheduled_days: 30,
        due_ms: now + 30 * 86_400_000,
        ..Default::default()
    };
    let entry = instance_store.get_or_insert(&id);
    entry.recognize = Some(future);
    entry.recall = Some(future);
    entry.reconstruct = Some(future);
    instance_store.save().unwrap();

    let recent = RecentDecks::load(dir.path().join("recent.json"));
    let mut icons = HashMap::new();
    let dto = deck_catalog(
        dir.path(),
        &recent,
        &instance_store,
        &HashMap::new(),
        true,
        &ImageKeys::from_secret([0; 16]),
        &mut icons,
        ReviewConfig::default(),
        &mut DeckCache::default(),
    )
    .unwrap();

    let letters = dto
        .folders
        .iter()
        .find(|f| f.name == "letters")
        .expect("letters folder row");
    assert_eq!(1, letters.members.len(), "row: {letters:?}");
    let member = &letters.members[0];
    assert!(
        !member.reviewable,
        "member badge must reflect the seeded instance store, not an empty \
         global default: {member:?}"
    );
}

#[test]
fn a_deck_that_fails_to_load_reports_nothing_reviewable_but_stays_selectable() {
    let dir = tempfile::tempdir().unwrap();
    // An unclosed cloze hole fails to parse: `Deck::load` errors.
    write_initialized(
        &dir.path().join("broken.md"),
        "## front\nanswer\n<!-- blank: span hidden=\"missing\" -->\n",
    );
    let recent = RecentDecks::load(dir.path().join("recent.json"));
    let entry = picker::catalog(dir.path(), &recent, &mut DeckCache::default())
        .unwrap()
        .into_iter()
        .find(|e| e.name == "broken.md")
        .expect("catalog lists the broken deck file even though it won't parse");
    assert!(
        Deck::load(&entry.path).is_err(),
        "fixture must actually fail to load"
    );

    let store = Store::open(dir.path().join("progress/deck1.json")).unwrap();
    let augment = AugmentCache::open_for_workspace(dir.path()).unwrap();
    let dto = deck_item_dto(
        &entry,
        &store,
        dir.path(),
        true,
        &augment,
        ReviewConfig::default(),
        &mut DeckCache::default(),
        &store.last_activity_by_deck(),
    );

    assert!(dto.selectable, "row: {dto:?}");
    assert_eq!(
        "error", dto.state,
        "a failed load must not read as new: {dto:?}"
    );
    assert_eq!(Some(DECK_ERROR_META), dto.meta.as_deref(), "row: {dto:?}");
    assert!(!dto.reviewable, "row: {dto:?}");
    assert!(!dto.reviewable_recognize, "row: {dto:?}");
    assert!(!dto.reviewable_recall, "row: {dto:?}");
    assert!(!dto.reviewable_reconstruct, "row: {dto:?}");
}

#[test]
fn a_workspace_member_that_fails_to_load_reds_out_but_stays_selectable() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("animals");
    std::fs::create_dir_all(ws.join("decks")).unwrap();
    std::fs::write(ws.join("alix.toml"), "title = \"Animals\"\n").unwrap();
    write_initialized(
        &ws.join("decks/good.md"),
        "## q1\na1\n<!-- id: card-qa -->\n",
    );
    write_initialized(
        &ws.join("decks/broken.md"),
        "## front\nanswer\n<!-- blank: span hidden=\"missing\" -->\n",
    );
    assert!(
        Deck::load(ws.join("decks/broken.md")).is_err(),
        "fixture must actually fail to load"
    );

    let global_store = Store::open(dir.path().join("global.json")).unwrap();
    let recent = RecentDecks::load(dir.path().join("recent.json"));
    let dto = deck_catalog(
        dir.path(),
        &recent,
        &global_store,
        &HashMap::new(),
        true,
        &ImageKeys::from_secret([0; 16]),
        &mut HashMap::new(),
        ReviewConfig::default(),
        &mut DeckCache::default(),
    )
    .unwrap();

    let animals = dto
        .workspaces
        .iter()
        .find(|row| row.name == "animals")
        .expect("animals workspace row");
    let member_named = |stem: &str| {
        animals
            .members
            .iter()
            .find(|m| m.name.ends_with(stem))
            .unwrap_or_else(|| panic!("{stem} member row: {animals:#?}"))
    };
    let broken = member_named("broken.md");
    assert_eq!(
        ("error", true, false, Some(DECK_ERROR_META)),
        (
            broken.state,
            broken.selectable,
            broken.reviewable,
            broken.meta.as_deref()
        ),
        "a member whose deck fails to load must red out, stay selectable: {broken:#?}"
    );
    let good = member_named("good.md");
    assert_ne!(
        "error", good.state,
        "a healthy sibling stays healthy: {good:#?}"
    );
}

#[test]
fn a_deck_with_an_unreadable_progress_document_reds_out_alone_in_the_catalog() {
    let dir = tempfile::tempdir().unwrap();
    write_initialized(
        &dir.path().join("good.md"),
        "## q\na\n<!-- id: card-qg -->\n",
    );
    write_initialized(
        &dir.path().join("bad.md"),
        "## q\na\n<!-- id: card-qb -->\n",
    );
    let progress = dir.path().join(".alix/progress");
    std::fs::create_dir_all(&progress).unwrap();
    std::fs::write(progress.join("deck-bad.json"), "{ corrupt").unwrap();

    let store = crate::state::open_aggregate_store_tolerant(dir.path()).unwrap();
    let augment = AugmentCache::open_for_workspace(dir.path()).unwrap();
    let recent = RecentDecks::load(dir.path().join("recent.json"));
    let entries = picker::catalog(dir.path(), &recent, &mut DeckCache::default()).unwrap();
    let row_for = |name: &str| {
        let entry = entries
            .iter()
            .find(|e| e.name == name)
            .unwrap_or_else(|| panic!("catalog lists {name}"));
        deck_item_dto(
            entry,
            &store,
            dir.path(),
            true,
            &augment,
            ReviewConfig::default(),
            &mut DeckCache::default(),
            &store.last_activity_by_deck(),
        )
    };

    let bad = row_for("bad.md");
    assert_eq!("error", bad.state, "row: {bad:?}");
    assert_eq!(
        Some("progress for this deck cannot be read; run alix doctor".to_string()),
        bad.meta,
        "the red row explains itself with the generic line"
    );
    assert!(
        bad.selectable,
        "the deck stays visible and selectable: {bad:?}"
    );
    assert!(!bad.reviewable, "row: {bad:?}");
    assert!(!bad.reviewable_recognize, "row: {bad:?}");
    assert!(!bad.reviewable_recall, "row: {bad:?}");
    assert!(!bad.reviewable_reconstruct, "row: {bad:?}");
    assert!(
        !bad.examable_now,
        "an exam would also write progress: {bad:?}"
    );
    assert!(!bad.mastered, "row: {bad:?}");

    let good = row_for("good.md");
    assert_ne!(
        "error", good.state,
        "the sibling must not red out: {good:?}"
    );
}

#[test]
fn browse_payload_select_phase_has_no_cards() {
    let dto = browse_payload(None);
    assert_eq!(dto.phase, "select");
    assert!(dto.cards.is_empty());
}

#[test]
fn browse_payload_renders_a_repeated_formula_once() {
    let card = Card::plain(
        Arc::from("s.md"),
        "$x^2$".to_string(),
        vec!["$x^2$".to_string()],
        vec![Note::plain("$x^2$".to_string())],
        1,
    );
    let browsing = Browsing {
        cards: vec![card.clone(), card],
        label: "math".to_string(),
        keys: ImageKeys::from_secret([0; 16]),
        images: HashMap::new(),
    };
    let before = crate::math::thread_render_count();
    let dto = browse_payload(Some(&browsing));
    assert_eq!(dto.cards.len(), 2);
    assert_eq!(crate::math::thread_render_count() - before, 1);
}

#[test]
#[ignore = "manual release-build math payload measurement"]
fn measure_math_state_and_browse_payloads() {
    let fixtures = [
        r"x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}",
        r"\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}",
        r"\sum_{n=1}^{\infty} \frac{1}{n^2} = \frac{\pi^2}{6}",
        r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}",
        r"\alpha_i^2 + \beta_j",
        r"\lim_{x \to 0} \frac{\sin x}{x} = 1",
        r"\nabla \times \mathbf{E} = -\frac{\partial \mathbf{B}}{\partial t}",
    ];
    let front = fixtures
        .iter()
        .map(|source| format!("${source}$"))
        .collect::<Vec<_>>()
        .join(" ");
    let current = Card::plain(
        Arc::from("math.md"),
        front,
        vec!["answer".to_string()],
        Vec::new(),
        1,
    );
    let before = crate::math::thread_render_count();
    let started = Instant::now();
    let view = crate::review::CardView::from(&current);
    let projection = started.elapsed();
    let started = Instant::now();
    let current_bytes = serde_json::to_vec(&view).unwrap().len();
    let serialization = started.elapsed();
    assert_eq!(crate::math::thread_render_count() - before, fixtures.len());
    eprintln!(
        "current formulas={} projection_us={} serialization_us={} bytes={current_bytes}",
        fixtures.len(),
        projection.as_micros(),
        serialization.as_micros()
    );

    let cards = (0..500)
        .map(|index| {
            let formula = format!("$x_{{{index}}}^2$");
            Card::plain(
                Arc::from("math.md"),
                formula.clone(),
                vec![formula],
                Vec::new(),
                index + 1,
            )
        })
        .collect();
    let browsing = Browsing {
        cards,
        label: "500 math cards".to_string(),
        keys: ImageKeys::from_secret([0; 16]),
        images: HashMap::new(),
    };
    let before = crate::math::thread_render_count();
    let started = Instant::now();
    let dto = browse_payload(Some(&browsing));
    let projection = started.elapsed();
    let started = Instant::now();
    let browse_bytes = serde_json::to_vec(&dto).unwrap().len();
    let serialization = started.elapsed();
    assert_eq!(crate::math::thread_render_count() - before, 500);
    eprintln!(
        "browse cards=500 formulas=1000 unique=500 projection_us={} serialization_us={} bytes={browse_bytes}",
        projection.as_micros(),
        serialization.as_micros()
    );
}

#[test]
fn review_state_select_phase_has_no_card() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("p.json")).unwrap();
    let dto = review_state(None, &store, None, 0);
    assert_eq!(dto.phase, "select");
    assert_eq!(dto.kind, "review");
    assert!(dto.card.is_none());
    // `done` is the session-end signal; `finished` is deliberately absent
    // from the wire contract.
    let json = serde_json::to_value(&dto).unwrap();
    assert!(json.get("finished").is_none());
}

#[test]
fn finished_review_uses_the_done_phase_not_a_finished_flag() {
    let dir = tempfile::tempdir().unwrap();
    let (mut r, _card, _deck) = one_card_reviewing(dir.path());
    let mut store = Store::open(dir.path().join("graded.json")).unwrap();
    r.session.grade(&mut store, Grade::Pass, now_ms());
    assert!(r.session.is_finished());
    let dto = review_state(Some(&r), &store, None, 0);
    assert_eq!(dto.phase, "done");
    assert_eq!(dto.kind, "review");
}

fn reviewing_at(deck: PathBuf, cards: Vec<Card>, store: &mut Store, depth: Depth) -> Reviewing {
    let session = Session::new(
        cards,
        store,
        Box::new(Fsrs::default()),
        crate::session::SessionOptions {
            depth,
            ..Default::default()
        },
        now_ms(),
    );
    let augment = crate::augment::AugmentCache::open(deck.with_extension("generated.json"));
    // Routed by the deck's own id (empty for a fixture with no
    // frontmatter), matching what its parsed cards carry as `deck_id`.
    let loaded = crate::deck::Deck::load(&deck).ok();
    let deck_id = loaded
        .as_ref()
        .and_then(|d| d.deck_token.clone())
        .unwrap_or_default();
    let topic_ids = HashMap::from([(
        deck_id.clone(),
        loaded.map(|d| d.topic_ids()).unwrap_or_default(),
    )]);
    let mut decks = HashMap::new();
    decks.insert(deck_id, deck);
    Reviewing::new(
        SessionBuild {
            session,
            label: "d.md".to_string(),
            decks,
            load_warnings: Vec::new(),
            topic_ids,
            links: HashMap::new(),
            browsable: std::collections::HashSet::new(),
            source_bases: HashMap::new(),
            topology_name: None,
            region_name: None,
            augment,
        },
        ImageKeys::from_secret([0; 16]),
    )
}

#[test]
fn state_reports_the_sessions_depth_and_typeline_mode() {
    let dir = tempfile::tempdir().unwrap();
    let deck = dir.path().join("d.md");
    let text = "## steps\nfirst\nsecond\n<!-- reveal: line -->\n<!-- id: card-q1 -->\n";
    std::fs::write(&deck, text).unwrap();
    let cards = crate::parser::parse_str("d.md", text).unwrap();
    let mut store = Store::open(dir.path().join("p.json")).unwrap();
    store.get_or_insert(&cards[0].id().unwrap()).introduced_ms = Some(0);
    let r = reviewing_at(deck, cards, &mut store, Depth::Reconstruct);

    let dto = review_state(Some(&r), &store, None, 0);
    assert_eq!(
        "reconstruct", dto.depth,
        "the DTO reports the session's depth"
    );
    assert_eq!(
        "typeline", dto.mode,
        "reconstruct + `reveal: line` types the next line"
    );
}

#[test]
fn explain_state_serves_the_keypoints_rubric_cached_or_fallback() {
    let dir = tempfile::tempdir().unwrap();
    let deck = dir.path().join("d.md");
    let text = "## why\nfirst fact\nsecond fact\n<!-- id: card-q1 -->\n";
    std::fs::write(&deck, text).unwrap();
    let cards = crate::parser::parse_str("d.md", text).unwrap();
    let mut store = Store::open(dir.path().join("p.json")).unwrap();
    store.get_or_insert(&cards[0].id().unwrap()).introduced_ms = Some(0);
    let mut r = reviewing_at(deck, cards.clone(), &mut store, Depth::Reconstruct);

    let fallback = review_state(Some(&r), &store, None, 0);
    assert_eq!(fallback.mode, "explain");
    assert_eq!(
        fallback.keypoints,
        Some(vec!["first fact".to_string(), "second fact".to_string()])
    );

    r.augment.set_keypoints(
        &cards[0].id().unwrap(),
        vec!["one claim".to_string()],
        cards[0].content_fingerprint,
    );
    let cached = review_state(Some(&r), &store, None, 0);
    assert_eq!(cached.keypoints, Some(vec!["one claim".to_string()]));
}

#[test]
fn recognize_state_quizzes_a_line_card_on_the_whole_sequence_not_a_single_step() {
    let dir = tempfile::tempdir().unwrap();
    let deck = dir.path().join("d.md");
    let text = "## steps\nfirst\nsecond\nthird\n<!-- reveal: line -->\n<!-- id: card-q1 -->\n";
    std::fs::write(&deck, text).unwrap();
    let cards = crate::parser::parse_str("d.md", text).unwrap();
    let id = cards[0].id().unwrap();
    let fingerprint = cards[0].content_fingerprint;
    let mut store = Store::open(dir.path().join("p.json")).unwrap();
    store.get_or_insert(&id).introduced_ms = Some(0);
    let mut r = reviewing_at(deck, cards, &mut store, Depth::Recognize);
    r.augment.set_distractors(
        &id,
        vec![
            "second\nfirst\nthird".to_string(),
            "third\nsecond\nfirst".to_string(),
            "first\nthird\nsecond".to_string(),
        ],
        fingerprint,
    );

    let dto = review_state(Some(&r), &store, None, 0);
    let opts = dto
        .choices
        .expect("cached whole-sequence distractors offer options");
    assert_eq!(choice::NUM_OPTIONS, opts.len());
    assert!(
        opts.contains(&"first\nsecond\nthird".to_string()),
        "the correct option is the whole back joined, matching `choice::build`'s answer_text"
    );
    for opt in &opts {
        assert!(
            opt.contains('\n'),
            "option {opt:?} is a single step, not a whole sequence"
        );
    }
}

#[test]
fn recognize_state_offers_no_choices_for_a_line_card_with_no_cached_distractors() {
    let dir = tempfile::tempdir().unwrap();
    let deck = dir.path().join("d.md");
    let text = "## steps\nfirst\nsecond\nthird\n<!-- reveal: line -->\n<!-- id: card-q1 -->\n";
    std::fs::write(&deck, text).unwrap();
    let cards = crate::parser::parse_str("d.md", text).unwrap();
    let mut store = Store::open(dir.path().join("p.json")).unwrap();
    store.get_or_insert(&cards[0].id().unwrap()).introduced_ms = Some(0);
    let r = reviewing_at(deck, cards, &mut store, Depth::Recognize);

    let dto = review_state(Some(&r), &store, None, 0);
    assert!(
        dto.choices.is_none(),
        "no cached distractors and no offline pool → the fallback signal"
    );
}

#[test]
fn recognize_state_reshuffles_choice_options_on_the_next_appearance_but_not_mid_poll() {
    let dir = tempfile::tempdir().unwrap();
    let deck = dir.path().join("d.md");
    let text = "## q\nanswer\n<!-- id: card-q1 -->\n";
    std::fs::write(&deck, text).unwrap();
    let cards = crate::parser::parse_str("d.md", text).unwrap();
    let id = cards[0].id().unwrap();
    let fingerprint = cards[0].content_fingerprint;
    let mut store = Store::open(dir.path().join("p.json")).unwrap();
    store.get_or_insert(&id).introduced_ms = Some(0);
    let mut r = reviewing_at(deck, cards, &mut store, Depth::Recognize);
    r.augment.set_distractors(
        &id,
        vec![
            "wrong one".to_string(),
            "wrong two".to_string(),
            "wrong three".to_string(),
        ],
        fingerprint,
    );

    let first = review_state(Some(&r), &store, None, 0)
        .choices
        .expect("a valid MC from the 3 cached AI distractors");
    let second = review_state(Some(&r), &store, None, 0)
        .choices
        .expect("still the same appearance");
    assert_eq!(first, second, "an idle poll must not reshuffle mid-answer");

    let mut now = now_ms();
    let mut saw_a_different_order = false;
    for _ in 0..5 {
        r.session.grade(&mut store, Grade::Fail, now);
        assert!(
            r.session.is_finished(),
            "the only card floors instead of resurfacing instantly"
        );
        now += crate::scheduler::DEFAULT_INTRODUCTION_COOLDOWN_MS;
        r.session.poll(&mut store, now);
        assert_eq!(
            Some(id.clone()),
            r.session.current().and_then(|c| c.id()),
            "past the floor, the card returns"
        );
        let later = review_state(Some(&r), &store, None, 0)
            .choices
            .expect("the next appearance still offers the MC");
        if later != first {
            saw_a_different_order = true;
        }
    }
    assert!(
        saw_a_different_order,
        "no later appearance ever varied the option order"
    );
}

#[test]
fn an_already_recognized_card_skips_the_introduction_mc() {
    let dir = tempfile::tempdir().unwrap();
    let deck = dir.path().join("d.md");
    let text = "## q\nanswer\n<!-- id: card-q1 -->\n";
    std::fs::write(&deck, text).unwrap();
    let cards = crate::parser::parse_str("d.md", text).unwrap();
    let mut store = Store::open(dir.path().join("p.json")).unwrap();
    let state = store.get_or_insert(&cards[0].id().unwrap());
    state.recognize = Some(crate::store::FsrsState {
        due_ms: 500,
        ..Default::default()
    });
    let r = reviewing_at(deck, cards, &mut store, Depth::Recall);

    let dto = review_state(Some(&r), &store, None, 0);
    assert!(!dto.introducing, "a recognized card isn't introduced cold");
    assert!(
        dto.choices.is_none(),
        "no recognition MC for an already-recognized card"
    );
    assert_eq!("recall", dto.depth);
}

#[test]
fn grade_names_map_to_grades() {
    assert!(matches!(Grade::Fail, Grade::Fail));
    assert_eq!(mode_name(Mode::LineByLine), "line");
    assert_eq!(mode_name(Mode::Flip), "flip");
    assert_eq!(mode_name(Mode::Explain), "explain");
}

#[test]
fn input_name_matches_clap_value_names() {
    assert_eq!(input_name(Input::Type), "type");
    assert_eq!(input_name(Input::Draw), "draw");
}

fn one_card_reviewing(dir: &Path) -> (Reviewing, Card, PathBuf) {
    let deck = dir.join("d.md");
    std::fs::write(&deck, "## front\nback\n<!-- id: card-q1 -->\n").unwrap();
    let mut store = Store::open(dir.join("p.json")).unwrap();
    let mut card = Card::plain(
        Arc::from("d.md"),
        "front".to_string(),
        vec!["back".to_string()],
        Vec::new(),
        1,
    );
    card.token = Some(Arc::from("card-q1"));
    // Deliberately not the filename: proves the routing below keys on
    // deck_id, not on `card.subject`.
    card.deck_id = Arc::from("one-card-deck");
    let session = Session::new(
        vec![card.clone()],
        &mut store,
        Box::new(Fsrs::default()),
        crate::session::SessionOptions::default(),
        now_ms(),
    );
    let mut decks = HashMap::new();
    decks.insert("one-card-deck".to_string(), deck.clone());
    let reviewing = Reviewing::new(
        SessionBuild {
            session,
            label: "d.md".to_string(),
            decks,
            load_warnings: Vec::new(),
            topic_ids: HashMap::new(),
            links: HashMap::new(),
            browsable: std::collections::HashSet::new(),
            source_bases: HashMap::new(),
            topology_name: None,
            region_name: None,
            augment: crate::augment::AugmentCache::open(deck.with_extension("generated.json")),
        },
        ImageKeys::from_secret([0; 16]),
    );
    (reviewing, card, deck)
}

#[test]
fn rotating_question_variants_preserves_and_returns_to_the_authored_front() {
    let dir = tempfile::tempdir().unwrap();
    let (mut reviewing, card, _deck) = one_card_reviewing(dir.path());
    let card_id = card.id().unwrap();
    reviewing.augment.set_variants(
        &card_id,
        vec!["a different question".to_string()],
        card.content_fingerprint,
    );
    reviewing.present_seq = 1;

    reviewing.rotate_variant();
    assert_eq!(
        "a different question",
        reviewing.session.current().unwrap().front
    );
    assert_eq!(
        Some("front"),
        reviewing.original_fronts.get(&card_id).map(String::as_str)
    );

    reviewing.rotate_variant();
    assert_eq!("front", reviewing.session.current().unwrap().front);
}

#[test]
fn poll_ask_records_answer_in_transcript() {
    let dir = tempfile::tempdir().unwrap();
    let (mut r, card, _deck) = one_card_reviewing(dir.path());
    let (tx, rx) = std::sync::mpsc::channel();
    r.ask.subject = card.id();
    r.ask.pending = Some(Pending {
        rx,
        job: ask::AskJob::default(),
        subject: r.ask.subject.clone(),
        purpose: Purpose::Question("why is s1 invalid?".to_string()),
        card,
    });
    assert_eq!((None, None), r.poll_ask());
    assert!(r.ask_dto(None, None).thinking);

    let answer = "```rust\nfn moved() {\n    drop(value);\n}\n```";
    tx.send(Reply::Answer(answer.to_string())).unwrap();
    assert_eq!((None, None), r.poll_ask());
    assert!(r.ask.pending.is_none());
    assert_eq!(1, r.ask.transcript.len());
    assert_eq!("why is s1 invalid?", r.ask.transcript[0].0);
    assert_eq!(answer, r.ask.transcript[0].1);
    let dto = r.ask_dto(None, None);
    assert!(
        matches!(
            dto.transcript[0].units.as_slice(),
            [crate::render::ContentUnit::Code { lines }]
                if lines == &["fn moved() {", "    drop(value);", "}"]
        ),
        "the settled answer must carry its parsed code unit: {:?}",
        dto.transcript[0].units
    );
    assert!(r.ask.cli.started); // later questions --resume
}

#[test]
fn ask_dto_reparses_a_transcript_entry_without_cached_units() {
    let dir = tempfile::tempdir().unwrap();
    let (mut r, _card, _deck) = one_card_reviewing(dir.path());
    r.ask.transcript.push((
        "why?".to_string(),
        "```rust\nfn fresh() {}\n```".to_string(),
    ));

    let dto = r.ask_dto(None, None);

    assert!(
        matches!(
            dto.transcript[0].units.as_slice(),
            [crate::render::ContentUnit::Code { lines }] if lines == &["fn fresh() {}"]
        ),
        "the raw transcript answer must be parsed when no cached units exist: {:?}",
        dto.transcript[0].units
    );
}

#[test]
fn ask_transcript_resets_when_the_card_changes() {
    let dir = tempfile::tempdir().unwrap();
    let (mut r, card, _deck) = one_card_reviewing(dir.path());
    r.ask
        .transcript
        .push(("old q".to_string(), "old a".to_string()));
    r.ask.noted_through = 1;
    r.ask.subject = Some("a-different-card-id".to_string());
    r.ask.cli.started = true;

    r.align_transcript();

    // Cleared and re-tagged, but the underlying Claude session (cli.started)
    // survives.
    assert!(r.ask.transcript.is_empty());
    assert_eq!(0, r.ask.noted_through);
    assert_eq!(card.id(), r.ask.subject);
    assert!(r.ask.cli.started);
}

#[test]
fn poll_ask_condense_appends_note_to_sidecar_and_live_card() {
    let dir = tempfile::tempdir().unwrap();
    let (mut r, card, deck) = one_card_reviewing(dir.path());
    r.ask.transcript.push(("q".to_string(), "a".to_string()));
    assert!(r.ask_dto(None, None).can_distill);
    let (tx, rx) = std::sync::mpsc::channel();
    r.ask.subject = card.id();
    r.ask.pending = Some(Pending {
        rx,
        job: ask::AskJob::default(),
        subject: r.ask.subject.clone(),
        purpose: Purpose::Condense,
        card,
    });
    let pending = r.ask_dto(None, None);
    assert!(pending.thinking);
    assert!(
        !pending.can_distill,
        "a running tutor call closes the distillation gate"
    );
    tx.send(Reply::Answer("- key insight to reread".to_string()))
        .unwrap();
    let (status, error) = r.poll_ask();
    assert_eq!(Some("note saved".to_string()), status);
    assert!(error.is_none());
    let authored = std::fs::read_to_string(&deck).unwrap();
    assert!(
        !authored.contains("key insight to reread"),
        "the authored deck must not carry the note:\n{authored}"
    );
    let text = std::fs::read_to_string(crate::personal::sidecar_path(&deck)).unwrap();
    assert!(text.contains("key insight to reread"), "sidecar:\n{text}");
    assert!(
        r.session
            .current()
            .and_then(|current| current.only_note())
            .is_some_and(|note| note.contains("key insight to reread"))
    );
    assert!(
        !r.ask_dto(None, None).can_distill,
        "the exchange that made the note has crossed the watermark"
    );

    let (tx, rx) = std::sync::mpsc::channel();
    r.ask.pending = Some(Pending {
        rx,
        job: ask::AskJob::default(),
        subject: r.ask.subject.clone(),
        purpose: Purpose::Question("next question".to_string()),
        card: r.session.current().unwrap().clone(),
    });
    tx.send(Reply::Answer("next answer".to_string())).unwrap();
    assert_eq!((None, None), r.poll_ask());
    assert!(
        r.ask_dto(None, None).can_distill,
        "the answer after the watermark can make a new note or card"
    );
}

#[cfg(unix)]
#[test]
fn condense_prompt_contains_only_exchanges_after_the_watermark() {
    let _lock = crate::testutil::exec_lock();
    let dir = tempfile::tempdir().unwrap();
    let (mut reviewing, card, _deck) = one_card_reviewing(dir.path());
    reviewing.ask.subject = card.id();
    reviewing.ask.transcript = vec![
        (
            "already noted question".to_string(),
            "already noted answer".to_string(),
        ),
        ("fresh question".to_string(), "fresh answer".to_string()),
    ];
    reviewing.ask.noted_through = 1;

    let prompt_path = dir.path().join("prompt");
    let cli = crate::testutil::fake_cli(
        dir.path(),
        &format!("cat > {}; printf '%s\\n' ignored", prompt_path.display()),
    );
    let config = crate::testutil::ask_config(&cli);
    assert!(reviewing.start_ask(&config, Audience::Adult, AskAction::Condense));
    reviewing
        .ask
        .pending
        .as_ref()
        .expect("the condense job started")
        .rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .expect("the fake backend completed");

    let prompt = std::fs::read_to_string(prompt_path).unwrap();
    assert!(!prompt.contains("already noted question"), "{prompt}");
    assert!(!prompt.contains("already noted answer"), "{prompt}");
    assert!(prompt.contains("Question: fresh question"), "{prompt}");
    assert!(prompt.contains("Answer: fresh answer"), "{prompt}");
}

#[test]
fn poll_ask_error_resets_session() {
    let dir = tempfile::tempdir().unwrap();
    let (mut r, card, _deck) = one_card_reviewing(dir.path());
    r.ask.cli.started = true;
    let (tx, rx) = std::sync::mpsc::channel();
    r.ask.subject = card.id();
    r.ask.pending = Some(Pending {
        rx,
        job: ask::AskJob::default(),
        subject: r.ask.subject.clone(),
        purpose: Purpose::Question("q".to_string()),
        card,
    });
    tx.send(Reply::Error("not logged in".to_string())).unwrap();
    let (status, error) = r.poll_ask();
    assert_eq!(Some("not logged in".to_string()), error);
    assert!(status.is_none());
    assert!(r.ask.pending.is_none());
    assert!(!r.ask.cli.started); // a fresh session next time
    assert!(r.ask.transcript.is_empty());
}

#[cfg(unix)]
#[test]
fn a_frozen_card_without_source_context_warns_and_still_uses_the_tutor() {
    let _lock = crate::testutil::exec_lock();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("alix.toml"), "").unwrap();
    std::fs::create_dir(dir.path().join("decks")).unwrap();
    std::fs::create_dir(dir.path().join("code")).unwrap();
    std::fs::write(dir.path().join("code/29.rs"), "fn real() {}\n").unwrap();
    let deck_path = dir.path().join("decks/d.md");
    std::fs::write(
        &deck_path,
        "---\nformat-version: 1\nid: \"deck-frozendeck1\"\ncite:\n  - src: code\n---\n## q\na\n\
         <!-- at: src:29.rs:1 -->\n",
    )
    .unwrap();
    crate::assets::freeze_member(&deck_path).unwrap();
    // Stamped as in production: an unstamped card has no token and is never
    // servable.
    crate::stamp::stamp_deck(&deck_path).unwrap();
    let deck = crate::deck::Deck::load(&deck_path).unwrap();
    let card = deck.cards[0].clone();
    assert!(card.citations[0].asset.is_some(), "the card is frozen");

    let mut store = Store::open(dir.path().join("p.json")).unwrap();
    let session = Session::new(
        vec![card.clone()],
        &mut store,
        Box::new(Fsrs::default()),
        crate::session::SessionOptions::default(),
        now_ms(),
    );
    let mut decks = HashMap::new();
    decks.insert("deck-frozendeck1".to_string(), deck_path);
    std::fs::remove_dir_all(dir.path().join("code")).unwrap();
    let browsable = std::collections::HashSet::from(["deck-frozendeck1".to_string()]);
    let mut source_bases = HashMap::new();
    source_bases.insert(
        "deck-frozendeck1".to_string(),
        CitationRoots::for_deck(&deck),
    );
    let mut r = Reviewing::new(
        SessionBuild {
            session,
            label: "d.md".to_string(),
            decks,
            load_warnings: Vec::new(),
            topic_ids: HashMap::new(),
            links: HashMap::new(),
            browsable,
            source_bases,
            topology_name: None,
            region_name: None,
            augment: crate::augment::AugmentCache::open(dir.path().join("a.generated.json")),
        },
        ImageKeys::from_secret([0; 16]),
    );

    let cli = crate::testutil::fake_reply(dir.path(), "from the frozen excerpt");
    let cfg = crate::testutil::ask_config(&cli);
    assert!(r.start_ask(
        &cfg,
        Audience::Adult,
        AskAction::Question("why?".to_string())
    ));

    let dto = r.ask_dto(None, None);
    assert!(dto.thinking);
    assert_eq!(Some(ask::FROZEN_ONLY_WARNING.to_string()), dto.status);
    for _ in 0..500 {
        let (_, error) = r.poll_ask();
        assert!(error.is_none(), "{error:?}");
        if !r.ask_dto(None, None).thinking {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        vec![("why?".to_string(), "from the frozen excerpt".to_string())],
        r.ask.transcript
    );
    assert_eq!(
        Some(ask::FROZEN_ONLY_WARNING.to_string()),
        r.ask_dto(None, None).status
    );
}

#[cfg(unix)]
#[test]
fn a_frozen_review_card_with_a_live_local_source_needs_no_fallback_warning() {
    let _lock = crate::testutil::exec_lock();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("alix.toml"), "").unwrap();
    std::fs::create_dir(dir.path().join("decks")).unwrap();
    std::fs::write(dir.path().join("source.rs"), "fn live() {}\n").unwrap();
    let deck_path = dir.path().join("decks/d.md");
    std::fs::write(
        &deck_path,
        "---\nformat-version: 1\nid: \"deck-livefrozen1\"\ncite:\n  - src: .\n---\n\
         ## q\na\n<!-- at: src:source.rs:1 -->\n<!-- id: card-livefrozen1 -->\n",
    )
    .unwrap();
    crate::assets::freeze_member(&deck_path).unwrap();
    crate::stamp::stamp_deck(&deck_path).unwrap();
    let deck = Deck::load(&deck_path).unwrap();
    let card = deck.cards[0].clone();
    assert!(card.citations[0].asset.is_some());

    let mut store = Store::open(dir.path().join("p.json")).unwrap();
    let session = Session::new(
        vec![card],
        &mut store,
        Box::new(Fsrs::default()),
        crate::session::SessionOptions::default(),
        now_ms(),
    );
    let deck_id = "deck-livefrozen1".to_string();
    let mut decks = HashMap::new();
    decks.insert(deck_id.clone(), deck_path);
    let browsable = std::collections::HashSet::from([deck_id.clone()]);
    let mut source_bases = HashMap::new();
    source_bases.insert(deck_id, CitationRoots::for_deck(&deck));
    let mut reviewing = Reviewing::new(
        SessionBuild {
            session,
            label: "d.md".to_string(),
            decks,
            load_warnings: Vec::new(),
            topic_ids: HashMap::new(),
            links: HashMap::new(),
            browsable,
            source_bases,
            topology_name: None,
            region_name: None,
            augment: AugmentCache::open(dir.path().join("augment.json")),
        },
        ImageKeys::from_secret([0; 16]),
    );
    let cli = crate::testutil::fake_reply(dir.path(), "answer");
    let cfg = crate::testutil::ask_config(&cli);

    assert!(reviewing.start_ask(
        &cfg,
        Audience::Adult,
        AskAction::Question("why?".to_string())
    ));
    assert_eq!(None, reviewing.ask_dto(None, None).status);
}

#[test]
fn poll_ask_draft_surfaces_a_parsed_card() {
    let dir = tempfile::tempdir().unwrap();
    let (mut r, card, _deck) = one_card_reviewing(dir.path());
    r.ask.transcript.push(("q".to_string(), "a".to_string()));
    assert!(r.ask_dto(None, None).can_distill);
    let (tx, rx) = std::sync::mpsc::channel();
    r.ask.subject = card.id();
    r.ask.pending = Some(Pending {
        rx,
        job: ask::AskJob::default(),
        subject: r.ask.subject.clone(),
        purpose: Purpose::DraftCard,
        card,
    });
    tx.send(Reply::Answer("## term?\ndefinition\n".to_string()))
        .unwrap();
    let (status, error) = r.poll_ask();
    assert_eq!(Some("card drafted".to_string()), status);
    assert!(error.is_none());
    let draft = r
        .ask_dto(None, None)
        .draft
        .expect("a draft should be surfaced");
    assert_eq!("term?", draft.front);
    assert_eq!(vec!["definition".to_string()], draft.back);
    assert!(
        !r.ask_dto(None, None).can_distill,
        "a drafted card crosses the same transcript watermark as a note"
    );
}

fn trace_deck(dir: &Path) -> crate::trace::Trace {
    std::fs::write(dir.join("source.txt"), "first\nsecond\nthird\n").unwrap();
    let path = dir.join("t.md");
    std::fs::write(
        &path,
        "---\ntrace: how `it` works\ncite:\n  - src: .\n---\n\
         ## Predict the `first` hop\n\
         it reads the `first` line\n\
         > [!NOTE]\n\
         > call `read`\n\
         <!-- given: line — the `input` line -->\n\
         <!-- at: src:source.txt:1 -->\n\
         <!-- id: card-t1 -->\n\
         ## Predict the second hop\n\
         it reads line two\n\
         <!-- at: src:source.txt:2 -->\n\
         <!-- id: card-t2 -->\n",
    )
    .unwrap();
    crate::source::stamp_citations(&path).unwrap();
    crate::trace::Trace::from_deck(&Deck::load(&path).unwrap()).unwrap()
}

#[test]
fn trace_dto_tracks_phase_excerpt_and_rail() {
    let dir = tempfile::tempdir().unwrap();
    let trace = trace_deck(dir.path());
    let mut store = Store::open(dir.path().join("p.json")).unwrap();
    let session = TraceSession::new(trace, crate::scheduler::Fsrs::default());
    let mut w = Tracing::new(session);

    let d = trace_dto(&w);
    assert_eq!("trace", d.kind);
    assert_eq!("predict", d.phase);
    assert_eq!(1, d.current);
    assert_eq!(2, d.total);
    assert_eq!(Some("Predict the `first` hop".to_string()), d.prompt);
    assert_eq!(vec!["line — the `input` line".to_string()], d.givens);
    assert!(
        d.description_runs
            .iter()
            .any(|run| run.code && run.text == "it")
    );
    assert!(
        d.prompt_runs
            .as_ref()
            .is_some_and(|runs| runs.iter().any(|run| run.code && run.text == "first"))
    );
    assert!(
        d.given_runs[0]
            .iter()
            .any(|run| run.code && run.text == "input")
    );
    assert!(d.excerpt.is_none());
    assert!(d.path[0].current && d.path[0].delta.is_none());

    w.session.predict("my guess".to_string());
    let d = trace_dto(&w);
    assert_eq!("reveal", d.phase);
    assert_eq!(Some("my guess".to_string()), d.prediction);
    let ex = d.excerpt.expect("reveal reads the source");
    assert_eq!(
        vec![(1, "first".to_string())],
        ex.lines
            .iter()
            .map(|l| (l.n, l.text.clone()))
            .collect::<Vec<_>>()
    );
    assert_eq!(vec!["it reads the `first` line".to_string()], d.points);
    assert!(
        d.point_runs[0]
            .iter()
            .any(|run| run.code && run.text == "first")
    );
    assert!(
        d.note_runs
            .as_ref()
            .is_some_and(|runs| runs.iter().any(|run| run.code && run.text == "read"))
    );

    w.session.grade(&mut store, Delta::Passed, 1000);
    let d = trace_dto(&w);
    assert_eq!("predict", d.phase);
    assert_eq!(2, d.current);
    assert_eq!(Some("passed"), d.path[0].delta);
    assert!(d.path[1].current);

    w.session.predict(String::new());
    w.session.grade(&mut store, Delta::Failed, 1001);
    let d = trace_dto(&w);
    assert_eq!("done", d.phase);
    assert!(
        d.path.iter().all(|hop| !hop.current),
        "a completed trace has no current hop: {:?}",
        d.path.iter().map(|hop| hop.current).collect::<Vec<_>>()
    );
    let s = d.summary.expect("done has a summary");
    assert_eq!((1, 0, 1), (s.passed, s.partly, s.failed));
    assert_eq!(vec![2], s.weak); // 1-based: the failed second hop
}

#[test]
fn trace_ask_condense_appends_a_note_to_the_checkpoint() {
    let dir = tempfile::tempdir().unwrap();
    let trace = trace_deck(dir.path());
    let deck_path = trace.deck_path.clone();
    let session = TraceSession::new(trace, crate::scheduler::Fsrs::default());
    let mut w = Tracing::new(session);
    w.session.predict("guess".to_string());

    let card = w.checkpoint_card().expect("a checkpoint card");
    assert_eq!(
        Some("Source excerpt:\n1: first\n\ncall `read`"),
        card.only_note()
    );
    let (tx, rx) = std::sync::mpsc::channel();
    w.ask.subject = w.session.checkpoint().map(|c| c.card_id.clone());
    w.ask.pending = Some(Pending {
        rx,
        job: ask::AskJob::default(),
        subject: w.ask.subject.clone(),
        purpose: Purpose::Condense,
        card,
    });
    tx.send(Reply::Answer(
        "- the read lock is released first".to_string(),
    ))
    .unwrap();

    let (status, error) = w.poll_ask();
    assert_eq!(Some("note saved".to_string()), status);
    assert!(error.is_none());
    let authored = std::fs::read_to_string(&deck_path).unwrap();
    assert!(
        !authored.contains("the read lock is released first"),
        "the authored trace deck must not carry the note:\n{authored}"
    );
    let text = std::fs::read_to_string(crate::personal::sidecar_path(&deck_path)).unwrap();
    assert!(
        text.contains("the read lock is released first"),
        "sidecar:\n{text}"
    );
}

#[cfg(unix)]
#[test]
fn a_frozen_trace_checkpoint_with_a_live_local_source_needs_no_fallback_warning() {
    let _lock = crate::testutil::exec_lock();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("alix.toml"), "").unwrap();
    let initial = trace_deck(dir.path());
    std::fs::create_dir(dir.path().join("decks")).unwrap();
    let deck_path = dir.path().join("decks/t.md");
    std::fs::rename(&initial.deck_path, &deck_path).unwrap();
    crate::stamp::stamp_deck(&deck_path).unwrap();
    crate::assets::freeze_member(&deck_path).unwrap();
    let trace = crate::trace::Trace::from_deck(&Deck::load(&deck_path).unwrap()).unwrap();
    assert!(
        trace
            .checkpoints
            .first()
            .and_then(|checkpoint| trace.browse_root(checkpoint))
            .is_some_and(|root| root.exists())
    );
    assert!(
        trace
            .checkpoints
            .first()
            .is_some_and(|checkpoint| trace.frozen_block(checkpoint).is_some())
    );
    let mut tracing = Tracing::new(TraceSession::new(trace, crate::scheduler::Fsrs::default()));
    let cli = crate::testutil::fake_reply(dir.path(), "answer");
    let mut cfg = crate::testutil::ask_config(&cli);
    cfg.source_access = true;

    assert!(tracing.start_ask(&cfg, Audience::Adult, Some("why?".to_string())));
    assert_eq!(None, tracing.ask_dto(None, None).status);
}

#[cfg(unix)]
#[test]
fn a_frozen_trace_checkpoint_without_reachable_source_warns_about_the_fallback() {
    let _lock = crate::testutil::exec_lock();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("alix.toml"), "").unwrap();
    let initial = trace_deck(dir.path());
    std::fs::create_dir(dir.path().join("decks")).unwrap();
    let deck_path = dir.path().join("decks/t.md");
    std::fs::rename(&initial.deck_path, &deck_path).unwrap();
    crate::stamp::stamp_deck(&deck_path).unwrap();
    crate::assets::freeze_member(&deck_path).unwrap();
    let trace = crate::trace::Trace::from_deck(&Deck::load(&deck_path).unwrap()).unwrap();
    assert!(
        trace
            .checkpoints
            .first()
            .is_some_and(|checkpoint| trace.frozen_block(checkpoint).is_some())
    );
    let mut tracing = Tracing::new(TraceSession::new(trace, crate::scheduler::Fsrs::default()));
    let cli = crate::testutil::fake_reply(dir.path(), "answer");
    let cfg = crate::testutil::ask_config(&cli);

    assert!(tracing.start_ask(&cfg, Audience::Adult, Some("why?".to_string())));
    assert_eq!(
        Some(ask::FROZEN_ONLY_WARNING.to_string()),
        tracing.ask_dto(None, None).status
    );
}

fn aug_card(front: &str, back: &str) -> Card {
    let mut card = Card::plain(
        Arc::from("d.md"),
        front.to_string(),
        vec![back.to_string()],
        Vec::new(),
        1,
    );
    card.token = Some(Arc::from(front.to_ascii_lowercase()));
    card
}

#[test]
fn augmenting_reports_coverage_and_removal_persists() {
    let dir = tempfile::tempdir().unwrap();
    let cache_path = dir.path().join("deck1.json");
    let cards = vec![aug_card("Q1", "a"), aug_card("Q2", "b")];

    let mut seed = AugmentCache::open(&cache_path);
    seed.set_distractors(
        &cards[0].id().unwrap(),
        vec!["x".into()],
        cards[0].content_fingerprint,
    );
    seed.set_note(
        &cards[1].id().unwrap(),
        "n".into(),
        cards[1].content_fingerprint,
    );
    seed.save().unwrap();

    let mut aug = Augmenting::open(
        "d.md".into(),
        cards.clone(),
        vec![],
        AugmentCache::open(&cache_path),
        None,
    );
    let dto = aug.dto();
    assert_eq!(2, dto.cards);
    assert!(dto.busy.is_none());
    let choices = dto.rows.iter().find(|r| r.kind == "choices").unwrap();
    assert_eq!((1, 2), (choices.covered, choices.eligible));
    let topo = dto.rows.iter().find(|r| r.kind == "topology").unwrap();
    assert!(topo.items.is_empty());

    assert!(aug.remove("choices", None));
    assert_eq!(
        0,
        aug.dto()
            .rows
            .iter()
            .find(|r| r.kind == "choices")
            .unwrap()
            .covered
    );
    let reloaded = AugmentCache::open(&cache_path);
    assert_eq!(
        None,
        reloaded.distractors(&cards[0].id().unwrap(), cards[0].content_fingerprint)
    );
    assert_eq!(
        Some("n"),
        reloaded.note(&cards[1].id().unwrap(), cards[1].content_fingerprint)
    );

    assert!(!aug.remove("bogus", None));
}

#[test]
fn augmenting_generate_is_a_noop_when_a_target_is_fully_covered() {
    let dir = tempfile::tempdir().unwrap();
    let cache_path = dir.path().join("deck1.json");
    let cards = vec![aug_card("Q", "a")];

    let mut seed = AugmentCache::open(&cache_path);
    seed.set_distractors(
        &cards[0].id().unwrap(),
        vec!["x".into()],
        cards[0].content_fingerprint,
    );
    seed.save().unwrap();

    let mut aug = Augmenting::open(
        "d.md".into(),
        cards,
        vec![],
        AugmentCache::open(cache_path),
        None,
    );
    let started = aug.generate_batch(
        vec![("choices".into(), None)],
        &AiConfig::default(),
        &AskConfig::default(),
    );
    assert!(!started);
    assert!(aug.dto().busy.is_none());
    assert_eq!(
        vec!["choices"],
        aug.dto().done,
        "no-gap target still counts as done"
    );
}

#[cfg(unix)]
#[test]
fn generate_batch_runs_every_target_even_after_one_fails() {
    let _g = crate::testutil::exec_lock();
    let dir = tempfile::tempdir().unwrap();
    let cache_path = dir.path().join("deck1.json");
    let cards = vec![aug_card("Q", "a")];
    let mut aug = Augmenting::open(
        "d.md".into(),
        cards,
        vec![],
        AugmentCache::open(cache_path),
        None,
    );

    let ai = AiConfig::default();
    let cli = crate::testutil::fake_reply(dir.path(), r#"{"0": "a note"}"#);
    let ask = crate::testutil::ask_config(&cli);

    assert!(aug.generate_batch(
        vec![("choices".into(), None), ("notes".into(), None)],
        &ai,
        &ask
    ));

    // Deadline-based: a fixed yield count can elapse before the fake CLI
    // processes even finish on a slow runner.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while std::time::Instant::now() < deadline {
        aug.poll(&ai, &ask);
        if aug.pending.is_none() && aug.queue.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(
        aug.pending.is_none() && aug.queue.is_empty(),
        "batch never finished draining"
    );

    let dto = aug.dto();
    assert_eq!(vec!["notes"], dto.done, "notes succeeded");
    assert_eq!(
        1,
        dto.failed.len(),
        "choices was attempted and failed, not skipped"
    );
    assert_eq!("choices", dto.failed[0].target);
    assert!(!dto.failed[0].error.is_empty());
}

#[test]
fn deck_drawer_dto_exposes_the_description_and_a_flat_heatmap() {
    let dir = tempfile::tempdir().unwrap();
    let deck_path = dir.path().join("rust.md");
    std::fs::write(
        &deck_path,
        "---\ntitle: Rust\ndescription: A short intro.\n---\n## q1\na1\n<!-- id: card-qa -->\n## q2\na2\n<!-- id: card-qb -->\n",
    )
    .unwrap();
    let deck = Deck::load(&deck_path).unwrap();

    let store = Store::open(dir.path().join("progress/deck1.json")).unwrap();
    let augment = AugmentCache::open_for_workspace(dir.path()).unwrap();

    let dto = deck_drawer_dto(&augment, &store, &deck, None);
    assert_eq!(Some("A short intro."), dto.description.as_deref());
    // One cell per stamped card; a never-presented card is the untouched tier.
    assert_eq!(
        vec![
            Cell {
                tier: CardTier::Unseen,
                locked: false
            },
            Cell {
                tier: CardTier::Unseen,
                locked: false
            }
        ],
        dto.heatmap
    );
    assert!(dto.topologies.is_empty());
}

#[test]
fn a_lan_pairing_reply_carries_a_qr_svg() {
    let pair = PairInfo {
        url: "http://192.168.1.2:7777/?token=ab".to_string(),
        lan: true,
    };
    let svg = if pair.lan {
        crate::qr::svg(&pair.url)
    } else {
        None
    };
    assert!(svg.unwrap().starts_with("<svg "));
}

#[cfg(unix)]
#[test]
fn a_frozen_diagram_is_reachable_through_the_image_allowlist_under_any_folder_name() {
    use std::os::unix::ffi::OsStrExt;
    let _lock = crate::testutil::exec_lock();
    // macOS file systems refuse a name that is not UTF-8.
    let prefixes: &[&[u8]] = if cfg!(target_os = "macos") {
        &[b"alix-"]
    } else {
        &[b"alix-", b"alix-\xe9t\xe9-"]
    };
    for &prefix in prefixes {
        let label = String::from_utf8_lossy(prefix).into_owned();
        let dir = tempfile::Builder::new()
            .prefix(std::ffi::OsStr::from_bytes(prefix))
            .tempdir()
            .unwrap();
        std::fs::write(dir.path().join("alix.toml"), "").unwrap();
        std::fs::create_dir(dir.path().join("decks")).unwrap();
        let deck_path = dir.path().join("decks/d.md");
        std::fs::write(
            &deck_path,
            "---\nformat-version: 1\nid: \"deck-diagram1\"\n---\n## q\n```mermaid\nflowchart LR\n A-->B\n```\nanswer\n",
        )
        .unwrap();
        let svg = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/labeled-sekien.svg"),
        )
        .unwrap();
        let tools = tempfile::tempdir().unwrap();
        let out = tools.path().join("sekien-out");
        std::fs::write(&out, format!("<!-- {{\"id\": 1}} -->\n{svg}")).unwrap();
        let cli = crate::testutil::fake_cli(
            tools.path(),
            &format!("cat >/dev/null; cat {}; exit 0", out.display()),
        );
        crate::assets::freeze_member_with(&deck_path, Some(cli.to_str().unwrap())).unwrap();
        let deck = crate::deck::Deck::load(&deck_path).unwrap();
        let card = &deck.cards[0];
        assert_eq!(
            1,
            card.resolved_diagrams.len(),
            "{label}: precondition: resolved"
        );

        let keys = ImageKeys::from_secret([0; 16]);
        let images = super::catalog::collect_images(&keys, &deck.cards);
        let png = &card.resolved_diagrams[0].png;
        let key = keys.key(png);
        assert_eq!(
            Some(png),
            images.get(&key),
            "{label}: the allowlist carries the raster under its key"
        );

        let view =
            crate::review::CardView::project(card, &mut crate::inline::DisplayProjector::default());
        let dto = super::dto::card_dto(&keys.for_card(card), view, None);
        let unit = dto
            .back_units
            .iter()
            .find_map(|unit| match unit {
                crate::render::ContentUnit::Diagram { src, .. } => Some(src.clone()),
                _ => None,
            })
            .expect("the fence slot holds the diagram unit");
        assert_eq!(
            format!("/img/{key}"),
            unit,
            "{label}: the served URL and the allowlist agree on the key"
        );
    }
}

/// A crumb paints every region of its topology, including cards the sitting
/// was scoped away from. The lock axis therefore has to be answered deck-wide;
/// answering it from the sitting's own slice reports an out-of-slice locked
/// card as unlocked.
#[test]
fn a_scoped_crumb_reports_a_locked_card_outside_the_sitting() {
    const PARENT: &str = "card-9w2c7x4k1m8q3z5t0v6b2n4d8f";
    const CHILD: &str = "card-3k5m9q2w7x4c1t8z0v6b2n4d8f";
    const DECK: &str = "## Parent\nparent answer\n<!-- id: card-9w2c7x4k1m8q3z5t0v6b2n4d8f -->\n\n### Child\nchild answer\n<!-- id: card-3k5m9q2w7x4c1t8z0v6b2n4d8f -->\n";

    let dir = tempfile::tempdir().unwrap();
    let deck = dir.path().join("d.md");
    std::fs::write(&deck, DECK).unwrap();
    std::fs::write(
        deck.with_extension("generated.json"),
        format!(
            r#"{{"version":1,"deck_id":"","revision":1,"cards":{{}},"topologies":[
                {{"name":"t","principle":"p","edges":[],"walk":[],
                  "regions":[{{"name":"r1","cards":["{PARENT}"]}},
                             {{"name":"r2","cards":["{CHILD}"]}}]}}]}}"#
        ),
    )
    .unwrap();

    let all = crate::parser::parse_str("", DECK).expect("the fixture parses");
    // The sitting is scoped to r1, so the locked child is not in its slice.
    let slice: Vec<Card> = all
        .iter()
        .filter(|c| c.id().as_deref() == Some(PARENT))
        .cloned()
        .collect();

    let mut store = Store::open(dir.path().join("p.json")).unwrap();
    // The gate is a property of the DECK, so the graph is built complete and
    // the region filter applied after, exactly as `assemble::select` does.
    let whole = crate::session::WholeDecks::of(&all, &store);
    let session = Session::from_subset(
        slice,
        &mut store,
        Box::new(Fsrs::default()),
        crate::session::SessionOptions::default(),
        now_ms(),
        whole,
    );
    let augment = AugmentCache::open_deck(deck.with_extension("generated.json"), "")
        .expect("the fixture augmentation loads");
    let mut decks = HashMap::new();
    decks.insert(String::new(), deck);
    let r = Reviewing::new(
        SessionBuild {
            session,
            label: "d.md".to_string(),
            decks,
            load_warnings: Vec::new(),
            topic_ids: HashMap::new(),
            links: HashMap::new(),
            browsable: std::collections::HashSet::new(),
            source_bases: HashMap::new(),
            topology_name: Some("t".to_string()),
            region_name: Some("r1".to_string()),
            augment,
        },
        ImageKeys::from_secret([0; 16]),
    );

    let dto = review_state(Some(&r), &store, None, 0);
    let card = dto.card.as_ref().expect("a card is presented");
    let crumb = card
        .crumb
        .as_ref()
        .expect("the topology gives the card a crumb");
    let r2 = crumb.cells.last().expect("the second region's cells");

    assert_eq!(1, r2.len(), "r2 holds exactly the child");
    assert!(
        r2[0].locked,
        "the child is gated behind an ungraduated parent, so its crumb cell is locked \
         even though the sitting was scoped to r1"
    );
}

#[cfg(unix)]
#[test]
fn a_review_tutor_pastes_the_cards_topic_or_leads_with_one_card_alone_line() {
    use crate::sources::testkit::{TOPIC_A, TOPIC_B, Workspace};

    let _lock = crate::testutil::exec_lock();
    let w = Workspace::new();
    w.write_live("a.rs", b"fn alpha_bytes() {}\n");
    let line = format!("{}\n", "x".repeat(79));
    w.write_live("big.txt", line.repeat(14_000).as_bytes());
    w.add(&["a.rs"], &[TOPIC_A]).unwrap();
    w.add(&["big.txt"], &[TOPIC_B]).unwrap();
    crate::stamp::stamp_deck(&w.deck()).unwrap();
    let deck = Deck::load(w.deck()).unwrap();
    let deck_id = deck.deck_token.clone().unwrap();
    let card_on = |front: &str| {
        deck.cards
            .iter()
            .find(|card| card.front == front)
            .unwrap()
            .clone()
    };
    let dir = tempfile::tempdir().unwrap();
    let cli = crate::testutil::fake_replies(dir.path(), &["first", "second", "third"]);
    let cfg = AskConfig {
        backend: crate::config::BackendKind::Codex,
        ..crate::testutil::ask_config(&cli)
    };
    let visible = "answering from the card alone: this topic's sources exceed codex's limit";

    for (step, front, questions, expected) in [
        (
            "a card of the small topic",
            "q1",
            vec!["why?"],
            vec!["first".to_string()],
        ),
        (
            "a card of the oversized topic",
            "q3",
            vec!["why?", "and?"],
            vec![format!("{visible}\n\nsecond"), "third".to_string()],
        ),
    ] {
        let mut store = Store::open(dir.path().join(format!("{front}.json"))).unwrap();
        let session = Session::new(
            vec![card_on(front)],
            &mut store,
            Box::new(Fsrs::default()),
            crate::session::SessionOptions::default(),
            now_ms(),
        );
        let mut reviewing = Reviewing::new(
            SessionBuild {
                session,
                label: "d.md".to_string(),
                decks: HashMap::from([(deck_id.clone(), w.deck())]),
                load_warnings: Vec::new(),
                topic_ids: HashMap::from([(deck_id.clone(), deck.topic_ids())]),
                links: HashMap::new(),
                browsable: std::collections::HashSet::new(),
                source_bases: HashMap::new(),
                topology_name: None,
                region_name: None,
                augment: AugmentCache::open(dir.path().join("augment.json")),
            },
            ImageKeys::from_secret([0; 16]),
        );
        for question in &questions {
            assert!(
                reviewing.start_ask(
                    &cfg,
                    Audience::Adult,
                    AskAction::Question(question.to_string())
                ),
                "{step}: the ask starts"
            );
            let deadline = Instant::now() + std::time::Duration::from_secs(10);
            while reviewing.ask_dto(None, None).thinking && Instant::now() < deadline {
                let (_, error) = reviewing.poll_ask();
                assert!(error.is_none(), "{step}: {error:?}");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        let answers: Vec<String> = reviewing
            .ask
            .transcript
            .iter()
            .map(|(_, a)| a.clone())
            .collect();
        assert_eq!(expected, answers, "{step}: the visible answers");
    }
    let first = std::fs::read_to_string(dir.path().join("prompt-1")).unwrap();
    assert!(
        first.contains("fn alpha_bytes() {}"),
        "the small topic is pasted: {first}"
    );
    let oversized = std::fs::read_to_string(dir.path().join("prompt-2")).unwrap();
    assert!(
        !oversized.contains(&"x".repeat(79)),
        "the oversized topic is not pasted"
    );
}

#[cfg(unix)]
#[test]
fn a_review_tutor_reports_source_damage_that_appears_after_its_first_answer() {
    use crate::sources::testkit::{TOPIC_A, Workspace};

    let _lock = crate::testutil::exec_lock();
    let w = Workspace::new();
    w.write_live("a.rs", b"fn alpha_bytes() {}\n");
    w.add(&["a.rs"], &[TOPIC_A]).unwrap();
    crate::stamp::stamp_deck(&w.deck()).unwrap();
    let deck = Deck::load(w.deck()).unwrap();
    let deck_id = deck.deck_token.clone().unwrap();
    let card = deck
        .cards
        .iter()
        .find(|card| card.front == "q1")
        .unwrap()
        .clone();
    let sources = deck.sources().unwrap().unwrap();
    let (source_id, row) = sources.manifest.sources.iter().next().unwrap();
    let display = row.path.parse::<crate::sources::DisplayPath>().unwrap();
    let copy = sources
        .dir
        .join(crate::sources::copy_name(source_id, &display));
    let dir = tempfile::tempdir().unwrap();
    let cli = crate::testutil::fake_replies(dir.path(), &["grounded", "card only"]);
    let cfg = AskConfig {
        backend: crate::config::BackendKind::Codex,
        ..crate::testutil::ask_config(&cli)
    };
    let mut store = Store::open(dir.path().join("store.json")).unwrap();
    let session = Session::new(
        vec![card],
        &mut store,
        Box::new(Fsrs::default()),
        crate::session::SessionOptions::default(),
        now_ms(),
    );
    let mut reviewing = Reviewing::new(
        SessionBuild {
            session,
            label: "d.md".to_string(),
            decks: HashMap::from([(deck_id.clone(), w.deck())]),
            load_warnings: Vec::new(),
            topic_ids: HashMap::from([(deck_id, deck.topic_ids())]),
            links: HashMap::new(),
            browsable: std::collections::HashSet::new(),
            source_bases: HashMap::new(),
            topology_name: None,
            region_name: None,
            augment: AugmentCache::open(dir.path().join("augment.json")),
        },
        ImageKeys::from_secret([0; 16]),
    );

    for (turn, question) in ["why?", "and now?"].into_iter().enumerate() {
        if turn == 1 {
            std::fs::remove_file(&copy).unwrap();
        }
        assert!(
            reviewing.start_ask(
                &cfg,
                Audience::Adult,
                AskAction::Question(question.to_string())
            ),
            "turn {turn}: the ask starts"
        );
        let deadline = Instant::now() + std::time::Duration::from_secs(10);
        while reviewing.ask_dto(None, None).thinking && Instant::now() < deadline {
            let (_, error) = reviewing.poll_ask();
            assert!(error.is_none(), "turn {turn}: {error:?}");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    let answers: Vec<&str> = reviewing
        .ask
        .transcript
        .iter()
        .map(|(_, answer)| answer.as_str())
        .collect();
    assert_eq!("grounded", answers[0], "the first answer used the source");
    assert!(
        answers[1]
            .starts_with("answering from the card alone: this deck's sources cannot be read: "),
        "the first answer after source damage must disclose the card-only fallback: {answers:?}"
    );
    assert_eq!(
        "card only",
        answers[1]
            .split_once("\n\n")
            .map_or(answers[1], |(_, answer)| answer),
        "the backend answer follows the visible damage line"
    );
}

#[test]
fn a_group_row_counts_one_deck_in_the_singular() {
    let dir = tempfile::tempdir().unwrap();
    for (name, decks) in [("solo", 1), ("pair", 2)] {
        let ws = dir.path().join(name);
        std::fs::create_dir_all(ws.join("decks")).unwrap();
        std::fs::write(ws.join("alix.toml"), "").unwrap();
        for n in 0..decks {
            write_initialized(
                &ws.join(format!("decks/d{n}.md")),
                &format!("## q\na\n<!-- id: card-{name}{n} -->\n"),
            );
        }
    }
    let global_store = Store::open(dir.path().join("global.json")).unwrap();
    let recent = RecentDecks::load(dir.path().join("recent.json"));
    let dto = deck_catalog(
        dir.path(),
        &recent,
        &global_store,
        &HashMap::new(),
        true,
        &ImageKeys::from_secret([0; 16]),
        &mut HashMap::new(),
        ReviewConfig::default(),
        &mut DeckCache::default(),
    )
    .unwrap();

    for (name, expected) in [("solo", "1 deck"), ("pair", "2 decks")] {
        let row = dto
            .workspaces
            .iter()
            .find(|w| w.name == name)
            .unwrap_or_else(|| panic!("{name} workspace row: {:?}", dto.workspaces));
        assert_eq!(Some(expected), row.meta.as_deref(), "{name}: {row:?}");
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum GateEvent {
    Parked,
    Finished,
    Ended,
}

#[derive(Default)]
struct GateState {
    armed: std::collections::HashSet<String>,
    panic_on: std::collections::HashSet<String>,
    counts: HashMap<(GateEvent, String), usize>,
}

#[derive(Default)]
pub(super) struct TestGate {
    state: std::sync::Mutex<GateState>,
    changed: std::sync::Condvar,
    failure: std::sync::Mutex<Option<OwnerFailure>>,
}

const GATE_BOUND: std::time::Duration = std::time::Duration::from_secs(30);

impl TestGate {
    pub(super) fn hold_failure(&self, failure: OwnerFailure) {
        *self
            .failure
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(failure);
    }

    fn held_failure(&self) -> OwnerFailure {
        self.failure
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
            .expect("the gated server hands over its owner failure")
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, GateState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn arm(&self, key: &str) {
        self.lock().armed.insert(key.to_string());
    }

    fn open(&self, key: &str) {
        self.lock().armed.remove(key);
        self.changed.notify_all();
    }

    fn release_all(&self) {
        self.lock().armed.clear();
        self.changed.notify_all();
    }

    fn panic_on(&self, key: &str) {
        self.lock().panic_on.insert(key.to_string());
    }

    fn count(&self, event: GateEvent, key: &str) {
        *self
            .lock()
            .counts
            .entry((event, key.to_string()))
            .or_default() += 1;
        self.changed.notify_all();
    }

    fn wait_for(&self, event: GateEvent, key: &str, count: usize) -> bool {
        let (_state, timeout) = self
            .changed
            .wait_timeout_while(self.lock(), GATE_BOUND, |state| {
                state
                    .counts
                    .get(&(event, key.to_string()))
                    .copied()
                    .unwrap_or_default()
                    < count
            })
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        !timeout.timed_out()
    }

    fn park(&self, key: &str) {
        let mut state = self.lock();
        if state.panic_on.remove(key) {
            drop(state);
            panic!("injected handler panic");
        }
        if !state.armed.contains(key) {
            return;
        }
        *state
            .counts
            .entry((GateEvent::Parked, key.to_string()))
            .or_default() += 1;
        self.changed.notify_all();
        let _open = self
            .changed
            .wait_while(state, |state| state.armed.contains(key))
            .unwrap_or_else(std::sync::PoisonError::into_inner);
    }
}

pub(super) struct RequestEnd {
    gate: Arc<TestGate>,
    key: String,
}

impl RequestEnd {
    pub(super) fn new(gate: Arc<TestGate>, key: String) -> Self {
        RequestEnd { gate, key }
    }
}

impl Drop for RequestEnd {
    fn drop(&mut self) {
        self.gate.count(GateEvent::Ended, &self.key);
    }
}

impl AppState {
    pub(super) fn park(&self, key: &str) {
        if let Some(gate) = &self.gate {
            gate.park(key);
        }
    }

    pub(super) fn finished(&self, key: &str) {
        if let Some(gate) = &self.gate {
            gate.count(GateEvent::Finished, key);
        }
    }
}

fn test_options(dir: &Path, address: SocketAddr) -> ReviewOptions {
    let config = crate::config::Config::default();
    let mut ask = config.ask;
    ask.command = dir
        .join("no-backend-in-transport-tests")
        .to_string_lossy()
        .into_owned();
    ReviewOptions {
        keys: config.keys,
        picker: config.picker,
        browse: config.browse,
        exam: config.exam,
        ai: config.ai,
        generate: config.generate,
        audience: config.serve.audience,
        auth: TEST_TOKEN.to_string(),
        profile: "test".to_string(),
        config_files: vec![],
        log_path: None,
        pair: PairInfo {
            url: format!("http://{address}/?token={TEST_TOKEN}"),
            lan: false,
        },
        tutorial_base: None,
        cfg: assemble::AssembleConfig {
            review: config.review,
            ask,
            pacing: assemble::Pacing {
                max_session: 10,
                new_cards_percent: 30,
            },
            instance_store: Some(dir.to_path_buf()),
            profile: Some("test".to_string()),
        },
    }
}

struct GatedServer {
    address: SocketAddr,
    stop: StopHandle,
    gate: Arc<TestGate>,
    thread: Option<std::thread::JoinHandle<Result<()>>>,
    dir: tempfile::TempDir,
}

impl GatedServer {
    fn start(blocking_threads: Option<usize>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        write_initialized(
            &dir.path().join("d.md"),
            "## q\na\n<!-- id: card-gated1 -->\n",
        );
        crate::sync::root_id(dir.path()).unwrap();
        let store = crate::state::open_aggregate_store(dir.path()).unwrap();
        let recent = RecentDecks::load(dir.path().join(".alix/recent.json"));
        let listener = crate::serve::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = listener.local_addr();
        let stop = listener.stop_handle();
        let opts = test_options(dir.path(), address);
        let gate = Arc::new(TestGate::default());
        let hooks = ServeHooks {
            blocking_threads,
            gate: Some(Arc::clone(&gate)),
        };
        let decks_root = dir.path().to_path_buf();
        let thread = std::thread::spawn(move || {
            serve_review(store, recent, decks_root, listener, opts, hooks)
        });
        GatedServer {
            address,
            stop,
            gate,
            thread: Some(thread),
            dir,
        }
    }

    fn finish(mut self) -> std::thread::Result<Result<()>> {
        self.stop.stop();
        self.thread
            .take()
            .expect("the server thread is joined once")
            .join()
    }
}

impl Drop for GatedServer {
    fn drop(&mut self) {
        self.gate.release_all();
        self.stop.stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn open_request(address: SocketAddr, method: &str, path: &str, body: &str) -> std::net::TcpStream {
    use std::io::Write;

    let mut stream = std::net::TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .unwrap();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {TEST_TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    stream
}

fn response_status(mut stream: std::net::TcpStream) -> Option<u16> {
    use std::io::Read;

    let mut response = Vec::new();
    stream.read_to_end(&mut response).ok()?;
    std::str::from_utf8(response.get(9..12)?).ok()?.parse().ok()
}

fn request_status(address: SocketAddr, method: &str, path: &str, body: &str) -> Option<u16> {
    response_status(open_request(address, method, path, body))
}

fn park_requests(
    server: &GatedServer,
    method: &str,
    path: &str,
    count: usize,
) -> Vec<std::thread::JoinHandle<Option<u16>>> {
    let key = format!("{method} {path}");
    server.gate.arm(&key);
    let body = if method == "POST" { "{}" } else { "" };
    (0..count)
        .map(|_| {
            let address = server.address;
            let (method, path) = (method.to_string(), path.to_string());
            std::thread::spawn(move || request_status(address, &method, &path, body))
        })
        .collect()
}

#[test]
fn health_answers_503_on_a_connection_open_when_an_owner_fails() {
    use std::io::Write;

    let server = GatedServer::start(None);
    let mut stream = std::net::TcpStream::connect(server.address).unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .unwrap();
    write!(
        stream,
        "GET /health HTTP/1.1\r\nHost: {}\r\n",
        server.address
    )
    .unwrap();
    stream.flush().unwrap();
    assert_eq!(
        Some(200),
        request_status(server.address, "GET", "/health", ""),
        "a later connection is answered, so the open one was accepted first"
    );

    server.gate.held_failure().trip();
    write!(stream, "Connection: close\r\n\r\n").unwrap();

    assert_eq!(
        Some(503),
        response_status(stream),
        "the open request after the failure"
    );
}

#[test]
fn a_wrong_method_answers_503_without_allow_once_an_owner_has_failed() {
    use std::io::{Read, Write};

    let server = GatedServer::start(None);
    let mut stream = std::net::TcpStream::connect(server.address).unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .unwrap();
    write!(
        stream,
        "PUT /api/version HTTP/1.1\r\nHost: {}\r\n",
        server.address
    )
    .unwrap();
    stream.flush().unwrap();
    assert_eq!(
        Some(200),
        request_status(server.address, "GET", "/health", ""),
        "a later connection is answered, so the open one was accepted first"
    );

    server.gate.held_failure().trip();
    write!(
        stream,
        "Authorization: Bearer {TEST_TOKEN}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();

    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let head = response.to_ascii_lowercase();
    assert!(
        head.starts_with("http/1.1 503") && !head.contains("\r\nallow:"),
        "{response}"
    );
}

#[test]
fn a_slow_owner_does_not_stall_other_routes() {
    let server = GatedServer::start(None);
    let parked = park_requests(&server, "GET", "/api/state", 3);
    assert!(
        server.gate.wait_for(GateEvent::Parked, "GET /api/state", 3),
        "three state requests park in their handlers"
    );

    assert_eq!(
        Some(200),
        request_status(server.address, "GET", "/api/version", ""),
        "the version route answers while three state handlers are held"
    );

    server.gate.open("GET /api/state");
    for request in parked {
        assert_eq!(
            Some(200),
            request.join().unwrap(),
            "a released state request"
        );
    }
}

#[test]
fn a_client_that_disconnects_does_not_cut_a_handler_short() {
    let server = GatedServer::start(None);
    let recent = server.dir.path().join(".alix/recent.json");
    assert_eq!(
        Some(200),
        request_status(server.address, "POST", "/api/select", r#"{"deck":"d.md"}"#)
    );
    assert_eq!(
        Some(200),
        request_status(server.address, "POST", "/api/deselect", "{}")
    );
    assert_eq!(
        Some(200),
        request_status(server.address, "GET", "/api/version", ""),
        "a Catalog round trip, queued behind the select's recent-history write"
    );
    assert!(
        std::fs::read_to_string(&recent).unwrap().contains("d.md"),
        "the selection is recorded as recent"
    );

    let between = "between POST /api/library/remove";
    server.gate.arm(between);
    let client = open_request(
        server.address,
        "POST",
        "/api/library/remove",
        r#"{"name":"d.md"}"#,
    );
    assert!(
        server.gate.wait_for(GateEvent::Parked, between, 1),
        "the remove handler parks after its first owner call"
    );
    client.shutdown(std::net::Shutdown::Both).unwrap();
    drop(client);
    assert!(
        server
            .gate
            .wait_for(GateEvent::Ended, "POST /api/library/remove", 1),
        "the server drops the request of a client that went away"
    );

    server.gate.open(between);
    assert!(
        server
            .gate
            .wait_for(GateEvent::Finished, "POST /api/library/remove", 1),
        "the handler runs to its end after the client went away"
    );
    assert!(
        !server.dir.path().join("d.md").exists(),
        "the first owner call removed the deck"
    );
    assert!(
        !std::fs::read_to_string(&recent).unwrap().contains("d.md"),
        "the second owner call forgot the deck from recent history"
    );
}

#[test]
fn law_a_parked_handler_on_any_route_leaves_the_others_answering() {
    let server = GatedServer::start(None);
    let mut failures = Vec::new();
    for route in ROUTES {
        if matches!(route.handler, Handler::Runtime(_)) {
            continue;
        }
        let method = method_name(route.method);
        let path = route.path.replace("{*rest}", "parked");
        let key = format!("{method} {path}");
        let parked = park_requests(&server, method, &path, 3);
        if !server.gate.wait_for(GateEvent::Parked, &key, 3) {
            failures.push(format!("{key}: three requests did not park"));
        }
        let probe = if route.path == "/api/version" {
            "/api/keys"
        } else {
            "/api/version"
        };
        let answered = request_status(server.address, "GET", probe, "");
        if answered != Some(200) {
            failures.push(format!(
                "{key}: GET {probe} answered {answered:?} while it was parked"
            ));
        }
        server.gate.open(&key);
        for request in parked {
            if request.join().unwrap().is_none() {
                failures.push(format!("{key}: a released request got no answer"));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn more_requests_than_blocking_threads_queue_and_all_answer() {
    let server = GatedServer::start(Some(2));
    let parked = park_requests(&server, "GET", "/api/state", 5);
    assert!(
        server.gate.wait_for(GateEvent::Parked, "GET /api/state", 2),
        "both blocking threads hold a state request"
    );

    server.gate.open("GET /api/state");
    let statuses: Vec<_> = parked
        .into_iter()
        .map(|request| request.join().unwrap())
        .collect();
    assert_eq!(vec![Some(200); 5], statuses, "every queued request answers");
}

#[test]
fn a_panicking_handler_answers_500_and_its_panic_ends_the_server_run() {
    let server = GatedServer::start(None);
    server.gate.panic_on("GET /api/state");

    assert_eq!(
        Some(500),
        request_status(server.address, "GET", "/api/state", ""),
        "the panicking request answers 500"
    );
    assert_eq!(
        Some(200),
        request_status(server.address, "GET", "/api/version", ""),
        "the server keeps answering after a handler panic"
    );

    let payload = server
        .finish()
        .expect_err("the handler panic is raised when the server run ends");
    assert_eq!(
        Some(&"injected handler panic"),
        payload.downcast_ref::<&str>(),
        "the first handler panic is the one raised"
    );
}

fn method_name(method: RouteMethod) -> &'static str {
    match method {
        RouteMethod::Get | RouteMethod::StateChangingGet => "GET",
        RouteMethod::Post => "POST",
    }
}

#[test]
fn the_router_serves_exactly_the_routes_of_the_table() {
    let server = GatedServer::start(None);
    let mut unserved = Vec::new();
    for route in ROUTES {
        let method = method_name(route.method);
        let path = route.path.replace("{*rest}", "served");
        let body = if route.method == RouteMethod::Post {
            "{}"
        } else {
            ""
        };
        let answered = request_status(server.address, method, &path, body);
        let key = format!("{method} {path}");
        if answered.is_none() || !server.gate.wait_for(GateEvent::Ended, &key, 1) {
            unserved.push(key);
        }
    }
    assert!(
        unserved.is_empty(),
        "routes of the table the router does not dispatch: {unserved:?}"
    );

    let mut registrations = Vec::new();
    let mut pending = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src/serve")];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            let source = std::fs::read_to_string(&path).unwrap();
            for (number, line) in source.lines().enumerate() {
                if line.contains(".route(") && !line.contains("line.contains(") {
                    registrations.push(format!("{}:{}", path.display(), number + 1));
                }
            }
        }
    }
    assert_eq!(
        1,
        registrations.len(),
        "the router registers paths in one loop over the table, nowhere else: {registrations:?}"
    );
    assert!(registrations[0].contains("router.rs"), "{registrations:?}");
}

struct SilentBody;

impl axum::body::HttpBody for SilentBody {
    type Data = axum::body::Bytes;
    type Error = std::io::Error;

    fn poll_frame(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<http_body::Frame<Self::Data>, Self::Error>>> {
        std::task::Poll::Pending
    }
}

#[test]
fn a_refused_body_is_discarded_until_its_byte_bound_or_its_time_bound() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap();
    let bound = std::time::Duration::from_secs(30);

    let discarded = runtime.block_on(discard(axum::body::Body::new(EndlessBody), 10, bound));
    assert_eq!(
        12, discarded,
        "the discard stops with the frame that reaches the 10-byte bound"
    );

    let discarded = runtime.block_on(discard(axum::body::Body::from(vec![7u8; 6]), 10, bound));
    assert_eq!(
        6, discarded,
        "a body that ends under the bound is read to its end"
    );

    let discarded = runtime.block_on(async {
        let started = tokio::time::Instant::now();
        let discarded = discard(axum::body::Body::new(SilentBody), 10, bound).await;
        (discarded, started.elapsed())
    });
    assert_eq!(
        (0, bound),
        discarded,
        "a body that never sends is dropped when the time bound passes"
    );
}

#[test]
fn a_disconnected_handlers_panic_survives_until_shutdown() {
    let server = GatedServer::start(None);
    let entry = "POST /api/library/remove";
    let between = "between POST /api/library/remove";
    let gate = Arc::clone(&server.gate);
    gate.arm(entry);
    gate.panic_on(between);
    let client = open_request(
        server.address,
        "POST",
        "/api/library/remove",
        r#"{"name":"d.md"}"#,
    );
    let parked = gate.wait_for(GateEvent::Parked, entry, 1);
    drop(client);
    let ended = gate.wait_for(GateEvent::Ended, entry, 1);
    gate.open(entry);
    let joined = server.finish();
    assert!(
        parked && ended,
        "the request must end before the handler resumes"
    );
    assert!(
        !gate.lock().panic_on.contains(between),
        "injected panic did not run"
    );
    let payload = joined.expect_err("shutdown lost the detached handler panic");
    assert_eq!(
        Some(&"injected handler panic"),
        payload.downcast_ref::<&str>()
    );
}

#[test]
fn a_new_gated_fixture_pairs_a_fresh_client() {
    use std::io::{Read, Write};
    let server = GatedServer::start(None);
    let mut raw = String::new();
    open_request(server.address, "GET", "/api/pair", "")
        .read_to_string(&mut raw)
        .unwrap();
    let pair: serde_json::Value =
        serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap();
    let url = pair["url"].as_str().unwrap();
    let token = url.split_once("?token=").map_or("", |(_, token)| token);
    let mut fresh = std::net::TcpStream::connect(server.address).unwrap();
    fresh.set_read_timeout(Some(GATE_BOUND)).unwrap();
    write!(
        fresh,
        "GET /api/version HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {token}\r\n\
         Connection: close\r\n\r\n",
        server.address
    )
    .unwrap();
    let received = response_status(fresh);
    server.finish().unwrap().unwrap();
    assert_eq!(
        Some(200),
        received,
        "new client using only the fixture pairing URL"
    );
}

#[test]
fn law_a_leased_download_states_its_exact_length_and_is_never_chunked() {
    use std::io::{Read, Write};

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let mut failures = Vec::new();
    for size in [
        0usize, 1, 32_767, 32_768, 32_769, 65_535, 65_536, 65_537, 1_048_576,
    ] {
        let lease = tempfile::tempdir().unwrap();
        let path = lease.path().join("pull.zip");
        let content: Vec<u8> = (0..size).map(|index| (index % 251) as u8).collect();
        std::fs::write(&path, &content).unwrap();
        let file = std::fs::File::open(&path).unwrap();
        let leased = Arc::new(std::sync::Mutex::new(Some((file, lease))));
        let app = axum::Router::new().fallback(move || {
            let leased = Arc::clone(&leased);
            async move {
                match leased.lock().unwrap().take() {
                    Some((file, lease)) => respond_download_file(
                        file,
                        size as u64,
                        lease,
                        "application/zip",
                        "pull.zip",
                    )
                    .into_response(),
                    None => {
                        axum::response::IntoResponse::into_response(axum::http::StatusCode::GONE)
                    }
                }
            }
        });
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let address = listener.local_addr().unwrap();
        let server = runtime.spawn(async move { axum::serve(listener, app).await });

        let mut stream = std::net::TcpStream::connect(address).unwrap();
        stream
            .write_all(b"GET /pull HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).unwrap();
        server.abort();

        let split = raw
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .unwrap_or(raw.len());
        let head = String::from_utf8_lossy(&raw[..split]).to_lowercase();
        let body = raw.get(split + 4..).unwrap_or_default();
        let header = |name: &str| {
            head.lines()
                .find_map(|line| line.strip_prefix(name))
                .map(|value| value.trim().to_string())
        };
        let observed = (
            header("content-length:"),
            header("transfer-encoding:"),
            body == content.as_slice(),
        );
        if observed != (Some(size.to_string()), None, true) {
            failures.push(format!(
                "{size} bytes: Content-Length {:?}, Transfer-Encoding {:?}, {} body bytes, body equals the file: {}",
                observed.0,
                observed.1,
                body.len(),
                observed.2
            ));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
