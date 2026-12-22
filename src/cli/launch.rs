use std::{
    io::Write,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::Path,
};

use alix::{
    assemble,
    config::{Config, ProfileSelection},
    recent::RecentDecks,
    serve,
    state::UserFiles,
    workspace,
};
use anyhow::{Context, Result};

use crate::LaunchArgs;

fn serve_addr(port: Option<u16>, local: bool, config: &Config) -> SocketAddr {
    let ip = if local {
        Ipv4Addr::LOCALHOST
    } else {
        Ipv4Addr::UNSPECIFIED
    };
    SocketAddr::from((ip, port.unwrap_or(config.serve.port)))
}

fn log_settings(config: &Config, targets: &[alix::log::Target]) -> alix::log::Settings {
    alix::log::Settings {
        max_bytes: config.log.max_bytes,
        verbose: config.log.verbose || !targets.is_empty(),
        stderr: alix::log::Targets::from_slice(targets),
    }
}

pub(crate) fn launch(args: LaunchArgs, selection: ProfileSelection) -> Result<()> {
    let ProfileSelection {
        name,
        decks_root,
        config,
        config_files,
    } = selection;
    let logging = log_settings(&config, &args.log);
    if let Err(error) = alix::log::init(&name, logging) {
        eprintln!("warning: could not open the server log: {error}");
    }
    let log_path = alix::log::log_path(&name);
    let user_root = workspace::root_store_path(&decks_root);
    let recent = RecentDecks::load(UserFiles::new(&user_root).recent());
    let instance_store = Some(user_root);
    let store = assemble::open_store_tolerant(instance_store.clone())?;
    let addr = serve_addr(args.port, args.local, &config);
    // Bind before announcing: a taken port errors here rather than after printing a success URL.
    let listener = serve::bind(addr)?;
    // Announce what the kernel bound, not what was asked: `--port 0` prints
    // the assigned port instead of an unreachable `:0` URL.
    let addr = listener.local_addr();
    serve::stop_on_signals(listener.stop_handle())?;
    let data_folder =
        alix::token_file::data_folder().context("cannot determine the alix data directory")?;
    let token = alix::token_file::load_or_mint_token_in(&data_folder, &name)?;
    let pacing = assemble::Pacing {
        max_session: args
            .session
            .or(config.review.max_session)
            .unwrap_or(alix::session::DEFAULT_MAX_SESSION),
        new_cards_percent: config
            .review
            .new_cards_percent
            .unwrap_or(alix::session::DEFAULT_NEW_CARDS_PERCENT),
    };

    alix::sync::root_id(&decks_root).with_context(|| {
        format!(
            "cannot record the served folder's sync identity in {}: the folder must be writable",
            decks_root.join(".alix").display()
        )
    })?;
    let pair = announce(addr, !args.local, &token, &decks_root);
    let tutorial_base =
        alix::tutorial::data_root().map(|root| alix::tutorial::base_dir(&root, &name));

    let opts = serve::ReviewOptions {
        keys: config.keys.clone(),
        picker: config.picker.clone(),
        browse: config.browse.clone(),
        exam: config.exam.clone(),
        ai: config.ai.clone(),
        generate: config.generate.clone(),
        audience: config.serve.audience,
        auth: token,
        profile: name.clone(),
        config_files,
        log_path,
        pair,
        tutorial_base,
        cfg: assemble::AssembleConfig {
            review: config.review,
            ask: config.ask.clone(),
            pacing,
            instance_store: instance_store.clone(),
            profile: Some(name),
        },
    };
    serve::run_review(store, recent, decks_root, listener, opts)
}

// Lenient on purpose: std's `println!` panics on EPIPE, and a long-running
// server must not die because the consumer of its stdout went away
// (`alix | head`, a pipe closed after reading the URL line).
macro_rules! say {
    ($out:expr, $($arg:tt)*) => {{
        let _ = writeln!($out, $($arg)*);
    }};
}

fn announce(addr: SocketAddr, lan: bool, token: &str, root: &Path) -> serve::PairInfo {
    announce_with(
        &mut std::io::stdout().lock(),
        addr,
        lan,
        lan.then(local_lan_ip).flatten(),
        token,
        root,
    )
}

/// The host lookup is the caller's, so the pairing URL is decided by a value
/// rather than by whatever the machine's routing table answers.
fn announce_with(
    out: &mut dyn Write,
    addr: SocketAddr,
    lan: bool,
    lan_ip: Option<IpAddr>,
    token: &str,
    root: &Path,
) -> serve::PairInfo {
    let root = abbreviate_home(root);
    let port = addr.port();
    let pair = match lan_ip {
        Some(ip) => serve::PairInfo {
            url: format!("http://{ip}:{port}/?token={token}"),
            lan: true,
        },
        None => serve::PairInfo {
            url: format!("http://127.0.0.1:{port}/?token={token}"),
            lan: false,
        },
    };
    say!(out, "alix {}", alix::long_version());
    match (lan, lan_ip) {
        (true, Some(ip)) => {
            say!(out, "Serving {root} at http://{ip}:{port}");
            let _ = write_pairing_block(out, port, lan_ip, token);
        }
        (true, None) => {
            say!(out, "Serving {root} on all interfaces, port {port}.");
            let _ = write_pairing_block(out, port, lan_ip, token);
        }
        (false, _) => {
            say!(
                out,
                "Serving {root} at {} Open it in your browser.",
                pair.url
            )
        }
    }
    say!(out, "Press Ctrl-C to stop.");
    pair
}

pub(crate) fn write_pairing_block(
    out: &mut dyn Write,
    port: u16,
    lan_ip: Option<IpAddr>,
    token: &str,
) -> std::io::Result<()> {
    match lan_ip {
        Some(ip) => {
            let url = format!("http://{ip}:{port}/?token={token}");
            writeln!(out, "On another device, open in a browser (or scan):")?;
            writeln!(out, "  {url}")?;
            write_qr(out, &url)?;
            writeln!(
                out,
                "Or pair the app with:  host {ip}  port {port}  token {token}"
            )
        }
        None => {
            writeln!(out, "On another device, open in a browser:")?;
            writeln!(out, "  http://<this-machine's-IP>:{port}/?token={token}")?;
            writeln!(
                out,
                "Or pair the app with:  host <this-machine's-IP>  port {port}  token {token}"
            )
        }
    }
}

fn abbreviate_home(path: &Path) -> String {
    if let Some(dirs) = directories::BaseDirs::new()
        && let Ok(rest) = path.strip_prefix(dirs.home_dir())
    {
        return format!("~/{}", rest.display());
    }
    path.display().to_string()
}

/// A UDP `connect` only resolves a route via the OS routing table; no packet
/// is actually sent.
// Called only from `announce`; additionally depends on a real OS routing
// table via a live UDP socket, which is not deterministic across CI network
// sandboxes even with a server harness.
#[cfg_attr(coverage_nightly, coverage(off))]
pub(crate) fn local_lan_ip() -> Option<IpAddr> {
    let socket = std::net::UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    socket.connect(("8.8.8.8", 80)).ok()?;
    Some(socket.local_addr().ok()?.ip())
}

/// Silently skipped when the text is too long; the printed URL above still works.
#[cfg_attr(coverage_nightly, coverage(off))]
fn write_qr(out: &mut dyn Write, text: &str) -> std::io::Result<()> {
    match alix::qr::terminal_blocks(text) {
        Some(q) => write!(out, "{q}"),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn a_launch_binds_every_interface_unless_local() {
        let config = Config::default();
        assert_eq!(
            Ipv4Addr::UNSPECIFIED,
            serve_addr(Some(0), false, &config).ip()
        );
        assert_eq!(Ipv4Addr::LOCALHOST, serve_addr(Some(0), true, &config).ip());
    }

    #[test]
    fn naming_a_live_log_target_also_enables_verbose_file_records() {
        let config = Config::default();
        assert!(!log_settings(&config, &[]).verbose);
        assert!(log_settings(&config, &[alix::log::Target::Http]).verbose);
    }

    #[test]
    fn qr_output_child() {
        if std::env::var_os("ALIX_QR_OUTPUT_CHILD").is_none() {
            return;
        }
        write_qr(
            &mut std::io::stdout(),
            "http://127.0.0.1:4321/?token=0123456789abcdef",
        )
        .unwrap();
    }

    #[test]
    fn print_qr_emits_the_terminal_rendering() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "launch::tests::qr_output_child", "--nocapture"])
            .env("ALIX_QR_OUTPUT_CHILD", "1")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(stdout.contains('█'), "{stdout}");
    }

    #[test]
    fn announce_local_only_returns_a_loopback_pair_that_preserves_its_token() {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, 4321));
        let root = Path::new("/tmp/does-not-need-to-exist");

        let with_token = announce(addr, false, "abc", root);
        assert_eq!(with_token.url, "http://127.0.0.1:4321/?token=abc");
        assert!(!with_token.lan);
    }

    #[test]
    fn abbreviate_home_prefixes_a_path_under_home_with_tilde() {
        let Some(dirs) = directories::BaseDirs::new() else {
            // No resolvable home dir here; nothing to verify.
            return;
        };
        let path = dirs.home_dir().join("decks").join("rust.md");
        let expected = format!("~/{}", Path::new("decks").join("rust.md").display());
        assert_eq!(abbreviate_home(&path), expected);
    }

    #[test]
    fn abbreviate_home_leaves_a_path_outside_home_unchanged() {
        let outside = PathBuf::from("/definitely-not-the-home-dir-xyz/decks/rust.md");
        if let Some(dirs) = directories::BaseDirs::new()
            && outside.starts_with(dirs.home_dir())
        {
            // Pathological environment (home dir at/above this path): skip
            // rather than assert something untrue here.
            return;
        }
        assert_eq!(abbreviate_home(&outside), outside.display().to_string());
    }

    #[test]
    fn the_launch_and_pair_print_the_same_pairing_block() {
        let addr = SocketAddr::from(([0, 0, 0, 0], 7780));
        let root = Path::new("/tmp/decks");
        for lan_ip in [Some(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 42))), None] {
            let mut launch = Vec::new();
            announce_with(&mut launch, addr, true, lan_ip, "tok", root);
            let mut pair = Vec::new();
            crate::profile::write_pair(&mut pair, "main", 7780, lan_ip, "tok", true).unwrap();

            let (launch, pair) = (
                String::from_utf8(launch).unwrap(),
                String::from_utf8(pair).unwrap(),
            );
            assert!(
                pair.contains("token tok") && launch.contains(&pair),
                "{lan_ip:?}: the launch printed\n{launch}\nand pair printed\n{pair}"
            );
        }
    }

    #[test]
    fn the_pairing_url_follows_the_supplied_host_address() {
        use std::net::{IpAddr, Ipv4Addr, SocketAddr};
        let addr = SocketAddr::from(([127, 0, 0, 1], 7780));
        let root = std::path::Path::new("/tmp/decks");
        let lan_ip = Some(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 42)));

        // A token and a resolved address pair over the LAN.
        let paired = announce_with(&mut Vec::new(), addr, true, lan_ip, "tok", root);
        assert_eq!("http://192.168.1.42:7780/?token=tok", paired.url);
        assert!(paired.lan);

        // No address resolved: fall back to loopback rather than inventing one.
        let unresolved = announce_with(&mut Vec::new(), addr, true, None, "tok", root);
        assert_eq!("http://127.0.0.1:7780/?token=tok", unresolved.url);
        assert!(!unresolved.lan);
    }
}
