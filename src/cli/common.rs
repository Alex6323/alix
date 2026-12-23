use std::{
    collections::BTreeMap,
    io::{BufRead, IsTerminal, Write},
    path::{Path, PathBuf},
};

use alix::{assemble::store_path_for, state, store::Store, workspace};
use anyhow::{Context, Result, bail};

pub(crate) struct Target {
    pub(crate) decks: Vec<PathBuf>,
    pub(crate) folder: bool,
}

impl Target {
    pub(crate) fn store_for_deck(&self, deck: &Path) -> Result<Store> {
        state::open_store(deck, &workspace::content_root(deck)).map_err(Into::into)
    }

    pub(crate) fn stores(&self) -> Result<Vec<Store>> {
        let mut decks_by_root: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
        for deck in &self.decks {
            decks_by_root
                .entry(workspace::content_root(deck))
                .or_default()
                .push(deck.clone());
        }
        decks_by_root
            .into_iter()
            .map(|(root, decks)| state::open_stores(&decks, &root).map_err(Into::into))
            .collect()
    }
}

pub(crate) fn expand_target(path: &Path) -> Result<Target> {
    if path.is_file() {
        return Ok(Target {
            decks: vec![path.to_path_buf()],
            folder: false,
        });
    }
    if !path.is_dir() {
        bail!("`{}` is neither a deck file nor a folder", path.display());
    }
    let decks = workspace::roots_under(path)
        .into_iter()
        .flat_map(|root| workspace::deck_files(&root))
        .collect::<Vec<_>>();
    if decks.is_empty() {
        bail!("no decks in `{}`", path.display());
    }
    Ok(Target {
        decks,
        folder: true,
    })
}

pub(crate) fn store_for(decks: &[PathBuf]) -> Result<Store> {
    let path =
        store_path_for(decks).ok_or_else(|| anyhow::anyhow!("decks do not share a store"))?;
    state::open_stores(decks, &path).map_err(Into::into)
}

pub(crate) fn confirm(prompt: &str, yes: bool) -> Result<bool> {
    if yes {
        return Ok(true);
    }
    if !std::io::stdin().is_terminal() {
        bail!("{prompt} (refusing without a terminal; pass --yes to proceed)");
    }
    print!("{prompt} [y/N] ");
    std::io::stdout().flush().ok();
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    let answer = line.trim().to_lowercase();
    Ok(answer == "y" || answer == "yes")
}

pub(crate) fn ask_profile_name(input: &mut dyn BufRead, output: &mut dyn Write) -> Result<String> {
    write!(output, "Profile name: ")?;
    output.flush()?;
    let mut line = String::new();
    if input.read_line(&mut line)? == 0 {
        bail!("a profile name is required");
    }
    let name = line.trim();
    alix::config::validate_profile_name(name)?;
    Ok(name.to_string())
}

pub(crate) fn ask_decks_root(
    input: &mut dyn BufRead,
    output: &mut dyn Write,
    offered: Option<&Path>,
) -> Result<PathBuf> {
    match offered {
        Some(path) => write!(output, "Decks root [{}]: ", path.display())?,
        None => write!(output, "Decks root: ")?,
    }
    output.flush()?;
    let mut line = String::new();
    if input.read_line(&mut line)? == 0 {
        bail!("a decks root is required");
    }
    let answer = line.trim();
    if answer.is_empty() {
        return offered
            .map(Path::to_path_buf)
            .context("a decks root is required");
    }
    absolute_decks_root(Path::new(answer))
}

fn resolve_decks_root(path: &Path, current: &Path, home: Option<&Path>) -> Result<PathBuf> {
    let path = alix::config::expand_decks_root_tilde(path, home)?;
    if path.is_absolute() {
        Ok(path)
    } else {
        Ok(current.join(path))
    }
}

pub(crate) fn absolute_decks_root(path: &Path) -> Result<PathBuf> {
    let current = std::env::current_dir().context("cannot determine the current directory")?;
    let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
    resolve_decks_root(path, &current, home.as_deref())
}

fn is_url(source: &str) -> bool {
    source.starts_with("http://") || source.starts_with("https://")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TreeSize {
    pub(crate) files: usize,
    pub(crate) bytes: u64,
}

impl TreeSize {
    pub(crate) fn human_bytes(&self) -> String {
        let b = self.bytes;
        if b < 1_024 {
            format!("{b} B")
        } else if b < 1_024 * 1_024 {
            format!("{:.1} KB", b as f64 / 1_024.0)
        } else {
            format!("{:.1} MB", b as f64 / (1_024.0 * 1_024.0))
        }
    }
}

const SKIP_DIRS: &[&str] = &[".git", "target", "node_modules"];

pub(crate) fn tree_size(root: &Path) -> TreeSize {
    let mut files: usize = 0;
    let mut bytes: u64 = 0;
    walk(root, &mut files, &mut bytes);
    TreeSize { files, bytes }
}

fn walk(dir: &Path, files: &mut usize, bytes: &mut u64) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() {
            let name = entry.file_name();
            if SKIP_DIRS.iter().any(|skip| name.to_str() == Some(skip)) {
                continue;
            }
            walk(&path, files, bytes);
        } else if meta.is_file() {
            *files += 1;
            *bytes += meta.len();
        }
    }
}

pub(crate) fn is_oversized(bytes: u64, threshold: u64) -> bool {
    bytes > threshold
}

pub(crate) fn preflight_source(source: &str, threshold: u64, yes: bool) -> Result<()> {
    // URLs are measured server-side (WebFetch); only local paths need a guard.
    if is_url(source) || threshold == 0 {
        return Ok(());
    }
    let path = std::path::Path::new(source);
    if !path.exists() {
        return Ok(());
    }
    let size = tree_size(path);
    if !is_oversized(size.bytes, threshold) {
        return Ok(());
    }
    let msg = format!(
        "source tree is {} files / {} — this may be a large model call",
        size.files,
        size.human_bytes()
    );
    if yes {
        eprintln!("warning: {msg}; proceeding (--yes)");
        return Ok(());
    }
    if !std::io::stdin().is_terminal() {
        bail!(
            "large source tree ({} files / {}); pass --yes to proceed",
            size.files,
            size.human_bytes()
        );
    }
    print!("{msg}. Proceed? [y/N] ");
    std::io::stdout().flush().ok();
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    let answer = line.trim().to_lowercase();
    if answer != "y" && answer != "yes" {
        bail!("aborted by user");
    }
    Ok(())
}

pub(crate) fn deck_out_dir(workspace: Option<&Path>, decks_root: &Path) -> Result<PathBuf> {
    match workspace {
        Some(dir) => {
            if !dir.is_dir() {
                bail!(
                    "no folder at {} — create the workspace first: alix workspace init {}",
                    dir.display(),
                    dir.display()
                );
            }
            if !workspace::has_manifest(dir) {
                bail!(
                    "{} is not a workspace; create it first: alix workspace init {}",
                    dir.display(),
                    dir.display()
                );
            }
            Ok(workspace::member_dir(dir))
        }
        None => Ok(decks_root.to_path_buf()),
    }
}

fn canonical_missing_path(path: &Path) -> Result<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .context("cannot determine the current directory")?
            .join(path)
    };
    let mut existing = absolute.as_path();
    let mut missing = Vec::new();
    while !existing.exists() {
        let name = existing
            .file_name()
            .context("an output path has no existing ancestor")?;
        missing.push(name.to_os_string());
        existing = existing
            .parent()
            .context("an output path has no existing ancestor")?;
    }
    let mut resolved = std::fs::canonicalize(existing)
        .with_context(|| format!("cannot resolve {}", existing.display()))?;
    for name in missing.into_iter().rev() {
        resolved.push(name);
    }
    Ok(resolved)
}

pub(crate) fn deck_output_target(dir: &Path, name: &str) -> Result<PathBuf> {
    deck_output_target_in_root(dir, name, dir)
}

pub(crate) fn deck_output_target_in_root(
    dir: &Path,
    name: &str,
    decks_root: &Path,
) -> Result<PathBuf> {
    let target = dir.join(name);
    if target
        .symlink_metadata()
        .is_ok_and(|metadata| metadata.is_symlink())
    {
        bail!(
            "output `{}` is a symbolic link; a deck is written to a regular file",
            target.display()
        );
    }
    let root = std::fs::canonicalize(decks_root)
        .with_context(|| format!("cannot resolve output folder {}", decks_root.display()))?;
    let resolved = canonical_missing_path(&target)?;
    if !resolved.starts_with(&root) {
        bail!(
            "output `{name}` escapes its profile's decks root `{}`",
            decks_root.display()
        );
    }
    Ok(target)
}

pub(crate) fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let kept: String = s.chars().take(max.saturating_sub(1)).collect();
    format!("{kept}…")
}

#[cfg(test)]
mod tests {
    use std::fs;
    #[cfg(target_os = "linux")]
    use std::{io::Write, process::Stdio};

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn profile_questions_use_only_a_supplied_answer_or_offer() {
        let mut output = Vec::new();
        let name = ask_profile_name(&mut "main\n".as_bytes(), &mut output).unwrap();
        assert_eq!("main", name);
        assert!(
            String::from_utf8(output)
                .unwrap()
                .starts_with("Profile name:")
        );

        let mut output = Vec::new();
        let offered = Path::new("/home/alex/decks");
        let root = ask_decks_root(&mut "\n".as_bytes(), &mut output, Some(offered)).unwrap();
        assert_eq!(offered, root);
        assert!(
            String::from_utf8(output)
                .unwrap()
                .contains("/home/alex/decks")
        );
    }

    #[test]
    fn a_tilde_answer_is_the_home_folder() {
        let current = Path::new("/work/current");
        let home = Path::new("/home/alex");
        assert_eq!(
            home.join("decks"),
            resolve_decks_root(Path::new("~/decks"), current, Some(home)).unwrap()
        );
        assert_eq!(
            current.join("decks"),
            resolve_decks_root(Path::new("decks"), current, Some(home)).unwrap()
        );
    }

    #[test]
    fn a_tilde_user_answer_is_refused() {
        let mut output = Vec::new();
        let error = ask_decks_root(&mut "~someone/decks\n".as_bytes(), &mut output, None)
            .unwrap_err()
            .to_string();

        assert_eq!("`~<user>` is not supported; give the full path", error);
        assert_eq!("Decks root: ", String::from_utf8(output).unwrap());
    }

    #[test]
    fn a_decks_root_answer_with_a_parent_component_is_refused() {
        let mut output = Vec::new();
        let error = ask_decks_root(
            &mut "/home/alex/link/../decks\n".as_bytes(),
            &mut output,
            None,
        )
        .unwrap_err()
        .to_string();

        assert_eq!("a decks root cannot contain `..`", error);
        assert_eq!("Decks root: ", String::from_utf8(output).unwrap());
    }

    #[test]
    fn a_question_without_a_usable_answer_fails() {
        let mut output = Vec::new();
        assert!(ask_profile_name(&mut "\n".as_bytes(), &mut output).is_err());
        assert!(ask_decks_root(&mut "".as_bytes(), &mut output, None).is_err());
    }

    #[cfg(target_os = "linux")]
    fn run_terminal_child(test: &str, answer: &str, env: &[(&str, &str)]) {
        let command = format!(
            "{} --exact {test} --nocapture",
            std::env::current_exe().unwrap().display()
        );
        let mut child = std::process::Command::new("script")
            .args(["-q", "-e", "-c", &command, "/dev/null"])
            .envs(env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(format!("{answer}\n").as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "answer {answer:?}: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn interactive_confirmation_child() {
        let Ok(expected) = std::env::var("ALIX_CONFIRM_EXPECTED") else {
            return;
        };
        assert_eq!(expected == "true", confirm("continue?", false).unwrap());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn interactive_confirmation_accepts_exact_yes_aliases_and_rejects_other_text() {
        for (answer, expected) in [("y", "true"), ("yes", "true"), ("no", "false")] {
            run_terminal_child(
                "common::tests::interactive_confirmation_child",
                answer,
                &[("ALIX_CONFIRM_EXPECTED", expected)],
            );
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn interactive_preflight_child() {
        let Ok(source) = std::env::var("ALIX_PREFLIGHT_SOURCE") else {
            return;
        };
        preflight_source(&source, 1, false).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn interactive_preflight_accepts_each_exact_yes_alias() {
        let dir = TempDir::new().unwrap();
        make_file(dir.path(), "source.txt", 2);
        let source = dir.path().to_str().unwrap();
        for answer in ["y", "yes"] {
            run_terminal_child(
                "common::tests::interactive_preflight_child",
                answer,
                &[("ALIX_PREFLIGHT_SOURCE", source)],
            );
        }
    }

    #[test]
    fn cli_and_server_resolve_every_deck_shape_to_its_colocated_dot_alix_store() {
        let dir = tempfile::tempdir().unwrap();
        let configured = dir.path().join("configured");
        let unrelated = dir.path().join("unrelated");
        let served = dir.path().join("served");
        let workspace = dir.path().join("workspace");
        let served_workspace = dir.path().join("served-workspace");
        for folder in [&configured, &unrelated, &served] {
            std::fs::create_dir_all(folder).unwrap();
        }
        for folder in [&workspace, &served_workspace] {
            std::fs::create_dir_all(folder.join(alix::workspace::DECKS)).unwrap();
            std::fs::write(folder.join("alix.toml"), "title = \"Workspace\"\n").unwrap();
        }
        let write_deck = |path: &Path, id: &str| {
            std::fs::write(
                path,
                format!(
                    "---\nformat-version: 1\nid: \"{id}\"\n---\n## q\na\n<!-- id: card-q -->\n"
                ),
            )
            .unwrap();
        };
        let workspace_member = workspace.join("decks/member.md");
        let configured_loose = configured.join("configured.md");
        let unrelated_loose = unrelated.join("unrelated.md");
        let served_plain = served.join("served.md");
        let served_member = served_workspace.join("decks/served.md");
        for (path, id) in [
            (&workspace_member, "deck-workspace"),
            (&configured_loose, "deck-configured"),
            (&unrelated_loose, "deck-unrelated"),
            (&served_plain, "deck-served"),
            (&served_member, "deck-servedworkspace"),
        ] {
            write_deck(path, id);
        }
        let rows = [
            (
                "workspace-member",
                workspace_member,
                workspace.clone(),
                workspace,
                "deck-workspace",
            ),
            (
                "configured-loose",
                configured_loose,
                configured.clone(),
                configured,
                "deck-configured",
            ),
            (
                "unrelated-loose",
                unrelated_loose,
                unrelated.clone(),
                unrelated,
                "deck-unrelated",
            ),
            (
                "served-plain",
                served_plain,
                served.clone(),
                served,
                "deck-served",
            ),
            (
                "served-workspace",
                served_member,
                served_workspace.clone(),
                served_workspace,
                "deck-servedworkspace",
            ),
        ];

        for (name, deck, server_folder, expected_root, deck_id) in rows {
            let expected = expected_root
                .join(".alix/progress")
                .join(format!("{deck_id}.json"));
            let cli = store_for(std::slice::from_ref(&deck)).unwrap();
            assert_eq!(expected, cli.path(), "{name}: CLI store");

            let server_root = alix::workspace::root_store_path(&server_folder);
            let server = alix::state::UserFiles::new(server_root).progress_for(deck_id);
            assert_eq!(expected, server, "{name}: server store");
        }
    }

    #[test]
    fn one_line_collapses_whitespace_runs_including_newlines() {
        assert_eq!("a b c", one_line("a\n  b\tc"));
    }

    #[test]
    fn truncate_only_appends_an_ellipsis_when_the_text_is_cut() {
        assert_eq!("hello", truncate("hello", 10));
        assert_eq!("hel…", truncate("hello world", 4));
    }

    fn make_file(dir: &Path, name: &str, size: usize) {
        fs::write(dir.join(name), vec![0u8; size]).unwrap();
    }

    #[test]
    fn tree_size_counts_files_and_bytes() {
        let dir = TempDir::new().unwrap();
        make_file(dir.path(), "a.txt", 100);
        make_file(dir.path(), "b.txt", 200);
        let size = tree_size(dir.path());
        assert_eq!(2, size.files);
        assert_eq!(300, size.bytes);
    }

    #[test]
    fn tree_size_recurses_into_subdirs() {
        let dir = TempDir::new().unwrap();
        let sub = dir.path().join("sub");
        fs::create_dir(&sub).unwrap();
        make_file(&sub, "c.txt", 50);
        make_file(dir.path(), "root.txt", 10);
        let size = tree_size(dir.path());
        assert_eq!(2, size.files);
        assert_eq!(60, size.bytes);
    }

    #[test]
    fn tree_size_skips_git_target_node_modules() {
        let dir = TempDir::new().unwrap();
        make_file(dir.path(), "real.txt", 10);

        for skip in [".git", "target", "node_modules"] {
            let d = dir.path().join(skip);
            fs::create_dir(&d).unwrap();
            make_file(&d, "hidden.txt", 999);
        }

        let size = tree_size(dir.path());
        assert_eq!(1, size.files);
        assert_eq!(10, size.bytes);
    }

    #[test]
    fn tree_size_is_zero_for_empty_dir() {
        let dir = TempDir::new().unwrap();
        let size = tree_size(dir.path());
        assert_eq!(0, size.files);
        assert_eq!(0, size.bytes);
    }

    #[test]
    fn is_oversized_uses_strict_greater_than() {
        assert!(!is_oversized(5_000_000, 5_000_000));
        assert!(is_oversized(5_000_001, 5_000_000));
        assert!(!is_oversized(0, 5_000_000));
    }

    #[test]
    fn url_detection_accepts_only_http_and_https_prefixes() {
        assert!(is_url("http://example.test"));
        assert!(is_url("https://example.test"));
        assert!(!is_url("ftp://example.test"));
        assert!(!is_url("notes/http://example.test"));
    }

    #[test]
    fn a_zero_preflight_threshold_disables_the_guard_for_nonempty_sources() {
        let dir = TempDir::new().unwrap();
        make_file(dir.path(), "source.txt", 1);

        preflight_source(dir.path().to_str().unwrap(), 0, false).unwrap();
    }

    #[test]
    fn human_bytes_formats_correctly() {
        assert_eq!(
            "512 B",
            TreeSize {
                files: 1,
                bytes: 512
            }
            .human_bytes()
        );
        assert_eq!(
            "1.0 KB",
            TreeSize {
                files: 1,
                bytes: 1_024
            }
            .human_bytes()
        );
        assert_eq!(
            "1.0 MB",
            TreeSize {
                files: 1,
                bytes: 1_024 * 1_024
            }
            .human_bytes()
        );
        assert_eq!(
            "2.0 KB",
            TreeSize {
                files: 1,
                bytes: 2_048
            }
            .human_bytes()
        );
        assert_eq!(
            "4.8 MB",
            TreeSize {
                files: 1,
                bytes: 5_000_000
            }
            .human_bytes()
        );
    }
}
