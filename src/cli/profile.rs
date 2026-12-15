use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use alix::config::{Audience, Config, ProfileFolder, validate_profile_name};
use anyhow::{Context, Result, bail};

use crate::{ProfileAddArgs, ProfileCommand, ProfileDefaultArgs, common::confirm};

pub(crate) fn profiles_dir() -> Result<PathBuf> {
    alix::config::profiles_dir().context("cannot determine the alix config directory")
}

pub(crate) fn config_path_in(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.toml"))
}

pub(crate) fn default_marker_in(dir: &Path) -> PathBuf {
    dir.join("default")
}

pub(crate) fn run(cmd: ProfileCommand) -> Result<()> {
    match cmd {
        ProfileCommand::Add(args) => add(args),
        ProfileCommand::List => list(),
        ProfileCommand::Remove(args) => remove(&args.name, args.yes),
        ProfileCommand::Default(args) => default_cmd(args),
        ProfileCommand::Launch(args) => launch_named(args),
    }
}

fn add(args: ProfileAddArgs) -> Result<()> {
    let dir = profiles_dir()?;
    let config = Config::load(None)?;
    add_in(&dir, &args, &config)
}

fn add_in(dir: &Path, args: &ProfileAddArgs, config: &Config) -> Result<()> {
    validate_profile_name(&args.name)?;
    let path = config_path_in(dir, &args.name);
    if path.exists() {
        bail!("profile `{}` already exists; remove it first", args.name);
    }

    let decks = args
        .decks
        .clone()
        .or_else(|| config.decks_dir())
        .context("cannot determine the decks directory")?;
    let mut folders = profile_folders_in(dir)?;
    folders.push(ProfileFolder {
        name: args.name.clone(),
        folder: decks.clone(),
    });
    if let Some(conflict) = alix::config::profile_folder_conflicts(&folders)?
        .into_iter()
        .find(|conflict| conflict.second.name == args.name)
    {
        bail!(
            "profile `{}` already serves `{}`, which overlaps this decks folder",
            conflict.first.name,
            conflict.first.folder.display()
        );
    }
    let decks = decks
        .to_str()
        .context("the decks path is not valid UTF-8")?;
    let port = args.port.unwrap_or(config.serve.port);
    let audience = match (args.kids, args.adult) {
        (true, _) => "kids",
        _ => "adult",
    };
    let token = crate::launch::generate_token()?;
    let toml = format!(
        "decks_dir = {decks:?}\n\n[serve]\nport = {port}\naudience = \"{audience}\"\ntoken = \"{token}\"\n"
    );

    fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    write_atomic(&path, &toml)?;
    let marker = default_marker_in(dir);
    if !marker.exists() {
        write_atomic(&marker, &format!("{}\n", args.name))?;
    }
    println!("wrote profile `{}` to {}", args.name, path.display());
    if args.kids {
        println!("this profile launches on your LAN with a stable token; bookmark its printed URL");
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
struct ProfileRow {
    name: String,
    audience: Audience,
    port: u16,
    decks: PathBuf,
    config: PathBuf,
}

fn list() -> Result<()> {
    let dir = profiles_dir()?;
    let rows = profile_rows_in(&dir)?;
    if rows.is_empty() {
        println!("no profiles yet; create one with `alix profile add <name>`");
        return Ok(());
    }

    let name_width = rows
        .iter()
        .map(|row| row.name.len())
        .max()
        .unwrap_or_default()
        .max("name".len());
    let decks_width = rows
        .iter()
        .map(|row| row.decks.display().to_string().len())
        .max()
        .unwrap_or_default()
        .max("decks".len());
    println!(
        "{:<name_width$}  {:<6}  {:>5}  {:<decks_width$}  config",
        "name", "flavor", "port", "decks"
    );
    for row in rows {
        let audience = match row.audience {
            Audience::Adult => "adult",
            Audience::Kids => "kids",
        };
        println!(
            "{:<name_width$}  {audience:<6}  {:>5}  {:<decks_width$}  {}",
            row.name,
            row.port,
            row.decks.display().to_string(),
            row.config.display()
        );
    }
    Ok(())
}

fn profile_rows_in(dir: &Path) -> Result<Vec<ProfileRow>> {
    let mut rows = Vec::new();
    for path in profile_paths_in(dir)? {
        let name = path
            .file_stem()
            .and_then(|name| name.to_str())
            .context("a profile filename is not valid UTF-8")?
            .to_string();
        let config = Config::load(Some(&path))?;
        let decks = config
            .decks_dir()
            .context("cannot determine the decks directory")?;
        rows.push(ProfileRow {
            name,
            audience: config.serve.audience,
            port: config.serve.port,
            decks,
            config: path,
        });
    }
    Ok(rows)
}

fn profile_paths_in(dir: &Path) -> Result<Vec<PathBuf>> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))? {
        let path = entry?.path();
        if path.is_file()
            && path
                .extension()
                .is_some_and(|extension| extension == "toml")
        {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

pub(crate) fn profile_folders_in(dir: &Path) -> Result<Vec<ProfileFolder>> {
    let mut folders = Vec::new();
    for path in profile_paths_in(dir)? {
        let name = path
            .file_stem()
            .and_then(|name| name.to_str())
            .context("a profile filename is not valid UTF-8")?
            .to_string();
        let config = Config::load(Some(&path))?;
        let folder = config
            .decks_dir()
            .context("cannot determine the decks directory")?;
        folders.push(ProfileFolder { name, folder });
    }
    Ok(folders)
}

fn remove(name: &str, yes: bool) -> Result<()> {
    let dir = profiles_dir()?;
    let data_root =
        alix::tutorial::data_root().context("cannot determine the alix data directory")?;
    remove_in(&dir, &data_root, name, yes)
}

fn remove_in(dir: &Path, data_root: &Path, name: &str, yes: bool) -> Result<()> {
    validate_profile_name(name)?;
    let path = config_path_in(dir, name);
    if !path.exists() {
        bail!("no profile `{name}` (looked in {})", path.display());
    }
    if !confirm(
        &format!("Delete profile `{name}` and its tutorial progress?"),
        yes,
    )? {
        return Ok(());
    }
    let removes_default = read_default_in(dir)?.as_deref() == Some(name);
    let tutorial = alix::tutorial::base_dir(data_root, Some(name));
    if tutorial.exists() {
        fs::remove_dir_all(&tutorial)
            .with_context(|| format!("cannot remove {}", tutorial.display()))?;
    }
    fs::remove_file(&path).with_context(|| format!("cannot remove {}", path.display()))?;
    if removes_default {
        let marker = default_marker_in(dir);
        fs::remove_file(&marker).with_context(|| format!("cannot remove {}", marker.display()))?;
    }
    println!("removed profile `{name}`");
    Ok(())
}

fn default_cmd(args: ProfileDefaultArgs) -> Result<()> {
    let dir = profiles_dir()?;
    default_cmd_in(&dir, args)
}

fn default_cmd_in(dir: &Path, args: ProfileDefaultArgs) -> Result<()> {
    let marker = default_marker_in(dir);
    if args.clear {
        if marker.exists() {
            fs::remove_file(&marker)
                .with_context(|| format!("cannot remove {}", marker.display()))?;
        }
        println!("default profile cleared");
        return Ok(());
    }

    if let Some(name) = args.name {
        validate_profile_name(&name)?;
        let path = config_path_in(dir, &name);
        if !path.exists() {
            bail!("no profile `{name}` (looked in {})", path.display());
        }
        fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        write_atomic(&marker, &format!("{name}\n"))?;
        println!("default profile: {name}");
        return Ok(());
    }

    match read_default_in(dir)? {
        Some(name) => println!("{name}"),
        None => println!("none"),
    }
    Ok(())
}

fn read_default_in(dir: &Path) -> Result<Option<String>> {
    let marker = default_marker_in(dir);
    if !marker.exists() {
        return Ok(None);
    }
    let name =
        fs::read_to_string(&marker).with_context(|| format!("cannot read {}", marker.display()))?;
    let name = name.trim();
    if name.is_empty() {
        Ok(None)
    } else {
        Ok(Some(name.to_string()))
    }
}

fn write_atomic(path: &Path, contents: &str) -> Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, contents).with_context(|| format!("cannot write {}", path.display()))?;
    fs::rename(&tmp, path).with_context(|| format!("cannot write {}", path.display()))
}

fn launch_named(args: Vec<String>) -> Result<()> {
    if args.len() != 1 {
        bail!("unknown profile command `{}`", args.join(" "));
    }
    launch_profile(&args[0])
}

pub(crate) fn launch_profile(name: &str) -> Result<()> {
    launch_profile_with_log(name, Vec::new())
}

pub(crate) fn launch_profile_with_log(name: &str, log: Vec<alix::log::Target>) -> Result<()> {
    validate_profile_name(name)?;
    let path = config_path_in(&profiles_dir()?, name);
    if !path.exists() {
        bail!("no profile `{name}` (looked in {})", path.display());
    }
    crate::launch::launch(
        crate::LaunchArgs {
            dir: None,
            port: None,
            lan: true,
            token: None,
            session: None,
            config: Some(path),
            log,
            launch_all: false,
        },
        name,
    )
}

pub(crate) fn instance_name_for_launch(config: Option<&Path>, dir: Option<&Path>) -> String {
    if let Some(name) = alix::config::profile_name_for(config) {
        return name;
    }
    if let Some(path) = config {
        return path_instance("config", path);
    }
    if let Some(path) = dir {
        return path_instance("scoped", path);
    }
    "default".into()
}

fn path_instance(kind: &str, path: &Path) -> String {
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    format!("{kind}:{}", canonical.display())
}

pub(crate) fn resolve_default() -> Result<Option<String>> {
    resolve_default_in(&profiles_dir()?)
}

fn resolve_default_in(dir: &Path) -> Result<Option<String>> {
    let Some(name) = read_default_in(dir)? else {
        return Ok(None);
    };
    validate_profile_name(&name)?;
    let path = config_path_in(dir, &name);
    if !path.exists() {
        bail!(
            "default profile `{name}` does not exist (looked in {})",
            path.display()
        );
    }
    Ok(Some(name))
}

pub(crate) fn launch_all(log: &[alix::log::Target]) -> Result<()> {
    let dir = profiles_dir()?;
    let plan = plan_launch_all(&dir)?;
    if plan.is_empty() {
        println!("no profiles to launch; create one with `alix profile add <name>`");
        return Ok(());
    }

    let name_width = plan
        .iter()
        .map(|(name, _)| name.len())
        .max()
        .unwrap_or_default();
    let host = crate::launch::local_lan_ip()
        .map(|ip| ip.to_string())
        .unwrap_or_else(|| "<this-machine's-IP>".to_string());
    let executable = env::current_exe().context("cannot determine the alix executable")?;
    let mut children = Vec::new();
    for (name, port) in plan {
        println!("{name:<name_width$} -> http://{host}:{port}");
        // Never drive this from a test: under a test harness `current_exe` is
        // the test binary and `profile` reads as a name filter, so each child
        // re-runs the spawning test and the machine forks until it dies.
        match Command::new(&executable)
            .args(launch_all_child_args(&name, log))
            .spawn()
        {
            Ok(child) => children.push((name, child)),
            Err(error) => eprintln!("profile `{name}` failed to launch: {error}"),
        }
    }

    // The children share the terminal's process group, so Ctrl-C reaches every server.
    for (name, mut child) in children {
        if let Some(message) = child_outcome(&name, child.wait()) {
            eprintln!("{message}");
        }
    }
    Ok(())
}

fn launch_all_child_args(name: &str, log: &[alix::log::Target]) -> Vec<String> {
    let mut args = Vec::new();
    if !log.is_empty() {
        args.push("--log".into());
        args.push(
            log.iter()
                .map(|target| target.name())
                .collect::<Vec<_>>()
                .join(","),
        );
    }
    args.push("profile".into());
    args.push(name.into());
    args
}

/// What a finished child means for the operator, separated from the spawning
/// so it can be exercised without one: `None` when nothing needs saying.
fn child_outcome(name: &str, waited: std::io::Result<std::process::ExitStatus>) -> Option<String> {
    match waited {
        Ok(status) if !status.success() => Some(format!("profile `{name}` exited with {status}")),
        Err(error) => Some(format!("could not wait for profile `{name}`: {error}")),
        _ => None,
    }
}

fn plan_launch_all(dir: &Path) -> Result<Vec<(String, u16)>> {
    let mut plan = Vec::new();
    for path in profile_paths_in(dir)? {
        let name = path
            .file_stem()
            .and_then(|name| name.to_str())
            .context("a profile filename is not valid UTF-8")?
            .to_string();
        let config = Config::load(Some(&path))?;
        plan.push((name, config.serve.port));
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use alix::config::ServeConfig;
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn config_path_is_name_dot_toml_under_the_dir() {
        let dir = Path::new("/cfg/profiles");
        assert_eq!(dir.join("timmy.toml"), config_path_in(dir, "timmy"));
        assert_eq!(dir.join("default"), default_marker_in(dir));
    }

    #[test]
    fn launch_inputs_select_stable_distinct_log_instances_without_exposing_paths() {
        assert_eq!(
            "timmy",
            instance_name_for_launch(Some(Path::new("/cfg/profiles/timmy.toml")), None)
        );
        let first = instance_name_for_launch(Some(Path::new("/one/config.toml")), None);
        let second = instance_name_for_launch(Some(Path::new("/two/config.toml")), None);
        assert!(first.starts_with("config:") && second.starts_with("config:"));
        assert_ne!(
            alix::log::log_path(&first),
            alix::log::log_path(&second),
            "independent config instances must never share a writer"
        );
        assert!(
            instance_name_for_launch(None, Some(Path::new("/private/decks")))
                .starts_with("scoped:")
        );
        assert_eq!("default", instance_name_for_launch(None, None));
    }

    #[test]
    fn profile_management_round_trips_configs_rows_and_removal() {
        let temp = TempDir::new().unwrap();
        let dir = temp.path().join("profiles");
        let decks = temp.path().join("timmy-decks");
        let config = Config {
            decks_dir: Some(temp.path().join("fallback-decks")),
            serve: ServeConfig {
                port: 9000,
                ..ServeConfig::default()
            },
            ..Config::default()
        };
        fs::create_dir_all(&decks).unwrap();
        let args = ProfileAddArgs {
            name: "timmy".to_string(),
            decks: Some(decks.clone()),
            port: Some(7002),
            kids: true,
            adult: false,
        };

        add_in(&dir, &args, &config).unwrap();
        let path = config_path_in(&dir, "timmy");
        let loaded = Config::load(Some(&path)).unwrap();
        assert_eq!(Some(decks.clone()), loaded.decks_dir);
        assert_eq!(7002, loaded.serve.port);
        assert_eq!(Audience::Kids, loaded.serve.audience);
        assert!(loaded.serve.token.is_some_and(|token| !token.is_empty()));
        assert!(add_in(&dir, &args, &config).is_err());

        assert_eq!(
            vec![ProfileRow {
                name: "timmy".to_string(),
                audience: Audience::Kids,
                port: 7002,
                decks,
                config: path.clone(),
            }],
            profile_rows_in(&dir).unwrap()
        );

        let data_root = temp.path().join("state");
        let own = data_root.join("tutorial/profiles/timmy");
        let other = data_root.join("tutorial/profiles/other");
        fs::create_dir_all(&own).unwrap();
        fs::create_dir_all(&other).unwrap();
        remove_in(&dir, &data_root, "timmy", true).unwrap();
        assert_eq!(
            (false, false, true),
            (path.exists(), own.exists(), other.exists()),
            "(profile config, own tutorial, other tutorial) after remove"
        );
        assert!(profile_rows_in(&dir).unwrap().is_empty());
    }

    #[test]
    fn a_tutorial_folder_that_cannot_be_removed_leaves_the_profile_intact() {
        let temp = TempDir::new().unwrap();
        let dir = temp.path().join("profiles");
        fs::create_dir_all(&dir).unwrap();
        let path = config_path_in(&dir, "timmy");
        fs::write(&path, "").unwrap();
        let data_root = temp.path().join("state");
        let tutorial = data_root.join("tutorial/profiles/timmy");
        fs::create_dir_all(tutorial.parent().unwrap()).unwrap();
        fs::write(&tutorial, "a file where the folder belongs").unwrap();

        assert!(remove_in(&dir, &data_root, "timmy", true).is_err());
        assert!(
            path.exists(),
            "profile config after a failed tutorial removal"
        );
    }

    #[test]
    fn profile_folder_overlap_is_one_law_for_create_and_doctor() {
        struct Case {
            name: &'static str,
            existing_parts: &'static [&'static str],
            candidate_parts: &'static [&'static str],
            create_candidate: bool,
            overlaps: bool,
        }

        let cases = [
            Case {
                name: "equal",
                existing_parts: &["decks"],
                candidate_parts: &["decks"],
                create_candidate: true,
                overlaps: true,
            },
            Case {
                name: "existing-contains-candidate",
                existing_parts: &["decks"],
                candidate_parts: &["decks", "child"],
                create_candidate: true,
                overlaps: true,
            },
            Case {
                name: "candidate-contains-existing",
                existing_parts: &["decks", "child"],
                candidate_parts: &["decks"],
                create_candidate: true,
                overlaps: true,
            },
            Case {
                name: "component-normalized-alias",
                existing_parts: &["decks", "a"],
                candidate_parts: &["decks", "b", "..", "a"],
                create_candidate: true,
                overlaps: true,
            },
            Case {
                name: "component-prefix-siblings",
                existing_parts: &["decks"],
                candidate_parts: &["decks-archive"],
                create_candidate: true,
                overlaps: false,
            },
            Case {
                name: "missing-nested-candidate",
                existing_parts: &["decks"],
                candidate_parts: &["decks", "future"],
                create_candidate: false,
                overlaps: true,
            },
            Case {
                name: "missing-sibling-candidate",
                existing_parts: &["decks"],
                candidate_parts: &["future"],
                create_candidate: false,
                overlaps: false,
            },
        ];

        for case in cases {
            let temp = TempDir::new().unwrap();
            let profiles = temp.path().join("profiles");
            let existing = case
                .existing_parts
                .iter()
                .fold(temp.path().to_path_buf(), |path, part| path.join(part));
            let candidate = case
                .candidate_parts
                .iter()
                .fold(temp.path().to_path_buf(), |path, part| path.join(part));
            fs::create_dir_all(&existing).unwrap();
            if case.create_candidate {
                fs::create_dir_all(&candidate).unwrap();
            }
            fs::create_dir_all(&profiles).unwrap();
            fs::write(
                config_path_in(&profiles, "anna"),
                format!("decks_dir = {:?}\n", existing.to_str().unwrap()),
            )
            .unwrap();
            let args = ProfileAddArgs {
                name: "bob".to_string(),
                decks: Some(candidate.clone()),
                port: None,
                kids: false,
                adult: false,
            };

            let added = add_in(&profiles, &args, &Config::default());
            if case.overlaps {
                let error = added.unwrap_err().to_string();
                assert_eq!(
                    format!(
                        "profile `anna` already serves `{}`, which overlaps this decks folder",
                        existing.display()
                    ),
                    error,
                    "{} must reject profile pair anna={} bob={}",
                    case.name,
                    existing.display(),
                    candidate.display()
                );
                fs::write(
                    config_path_in(&profiles, "bob"),
                    format!("decks_dir = {:?}\n", candidate.to_str().unwrap()),
                )
                .unwrap();
            } else {
                assert!(
                    added.is_ok(),
                    "{} must accept profile pair anna={} bob={}",
                    case.name,
                    existing.display(),
                    candidate.display()
                );
            }

            let errors = crate::doctor::profile_folder_errors(&profiles).unwrap();
            let expected = case.overlaps.then(|| {
                format!(
                    "profiles `anna` and `bob` serve overlapping decks folders `{}` and `{}`",
                    existing.display(),
                    candidate.display()
                )
            });
            assert_eq!(
                expected.into_iter().collect::<Vec<_>>(),
                errors,
                "{} doctor result for profile pair anna={} bob={}",
                case.name,
                existing.display(),
                candidate.display()
            );
        }

        let temp = TempDir::new().unwrap();
        let profiles = temp.path().join("profiles");
        let root = temp.path().join("decks");
        let child = root.join("child");
        let sibling = temp.path().join("decks-archive");
        fs::create_dir_all(&child).unwrap();
        fs::create_dir_all(&sibling).unwrap();
        fs::create_dir_all(&profiles).unwrap();
        for (name, folder) in [
            ("anna", root.as_path()),
            ("bob", child.as_path()),
            ("carol", child.as_path()),
            ("dora", sibling.as_path()),
        ] {
            fs::write(
                config_path_in(&profiles, name),
                format!("decks_dir = {:?}\n", folder.to_str().unwrap()),
            )
            .unwrap();
        }
        assert_eq!(
            vec![
                format!(
                    "profiles `anna` and `bob` serve overlapping decks folders `{}` and `{}`",
                    root.display(),
                    child.display()
                ),
                format!(
                    "profiles `anna` and `carol` serve overlapping decks folders `{}` and `{}`",
                    root.display(),
                    child.display()
                ),
                format!(
                    "profiles `bob` and `carol` serve overlapping decks folders `{}` and `{}`",
                    child.display(),
                    child.display()
                ),
            ],
            crate::doctor::profile_folder_errors(&profiles).unwrap(),
            "doctor must report pairs anna/bob {}/{}, anna/carol {}/{}, and bob/carol {}/{} once while excluding sibling dora={}",
            root.display(),
            child.display(),
            root.display(),
            child.display(),
            child.display(),
            child.display(),
            sibling.display()
        );

        #[cfg(unix)]
        {
            let temp = TempDir::new().unwrap();
            let profiles = temp.path().join("profiles");
            let real = temp.path().join("real-decks");
            let alias = temp.path().join("linked-decks");
            fs::create_dir_all(&real).unwrap();
            fs::create_dir_all(&profiles).unwrap();
            std::os::unix::fs::symlink(&real, &alias).unwrap();
            fs::write(
                config_path_in(&profiles, "anna"),
                format!("decks_dir = {:?}\n", real.to_str().unwrap()),
            )
            .unwrap();
            let args = ProfileAddArgs {
                name: "bob".to_string(),
                decks: Some(alias.clone()),
                port: None,
                kids: false,
                adult: false,
            };

            assert_eq!(
                format!(
                    "profile `anna` already serves `{}`, which overlaps this decks folder",
                    real.display()
                ),
                add_in(&profiles, &args, &Config::default())
                    .unwrap_err()
                    .to_string(),
                "symlink-alias pair anna={} bob={} must be rejected",
                real.display(),
                alias.display()
            );
            fs::write(
                config_path_in(&profiles, "bob"),
                format!("decks_dir = {:?}\n", alias.to_str().unwrap()),
            )
            .unwrap();
            assert_eq!(
                vec![format!(
                    "profiles `anna` and `bob` serve overlapping decks folders `{}` and `{}`",
                    real.display(),
                    alias.display()
                )],
                crate::doctor::profile_folder_errors(&profiles).unwrap(),
                "doctor must report symlink-alias pair anna={} bob={} once",
                real.display(),
                alias.display()
            );
        }
    }

    #[test]
    fn profile_sync_root_identity_is_one_doctor_law() {
        struct Case {
            name: &'static str,
            roots: &'static [Option<&'static str>],
            nested: bool,
            expected: &'static [&'static str],
        }

        let id = "root-00000000000000000000000000";
        for case in [
            Case {
                name: "one-profile-without-id",
                roots: &[None],
                nested: false,
                expected: &[],
            },
            Case {
                name: "one-profile-with-id",
                roots: &[Some("root-00000000000000000000000000")],
                nested: false,
                expected: &[],
            },
            Case {
                name: "malformed-id",
                roots: &[Some("not-a-root")],
                nested: false,
                expected: &["profile `anna`", ".alix/sync.toml", "root_id"],
            },
            Case {
                name: "duplicate-id",
                roots: &[
                    Some("root-00000000000000000000000000"),
                    Some("root-00000000000000000000000000"),
                ],
                nested: false,
                expected: &[
                    "profiles `anna` and `bob`",
                    "root-00000000000000000000000000",
                ],
            },
            Case {
                name: "nested-root",
                roots: &[None],
                nested: true,
                expected: &["profile `anna`", "nested/.alix/sync.toml"],
            },
        ] {
            let temp = TempDir::new().unwrap();
            let profiles = temp.path().join("profiles");
            fs::create_dir_all(&profiles).unwrap();
            for (index, root_id) in case.roots.iter().enumerate() {
                let profile = ["anna", "bob"][index];
                let folder = temp.path().join(format!("decks-{profile}"));
                fs::create_dir_all(&folder).unwrap();
                fs::write(
                    config_path_in(&profiles, profile),
                    format!("decks_dir = {:?}\n", folder.to_str().unwrap()),
                )
                .unwrap();
                if let Some(root_id) = root_id {
                    fs::create_dir_all(folder.join(".alix")).unwrap();
                    fs::write(
                        folder.join(".alix/sync.toml"),
                        format!("root_id = {root_id:?}\n"),
                    )
                    .unwrap();
                }
                if case.nested {
                    fs::create_dir_all(folder.join("nested/.alix")).unwrap();
                    fs::write(
                        folder.join("nested/.alix/sync.toml"),
                        format!("root_id = {id:?}\n"),
                    )
                    .unwrap();
                }
            }

            let errors = crate::doctor::profile_folder_errors(&profiles).unwrap();
            if case.expected.is_empty() {
                assert!(
                    errors.is_empty(),
                    "{} must be clean: {errors:#?}",
                    case.name
                );
            } else {
                assert_eq!(
                    1,
                    errors.len(),
                    "{} must report one row: {errors:#?}",
                    case.name
                );
                for expected in case.expected {
                    assert!(
                        errors[0].contains(expected),
                        "{} error must name {expected:?}: {}",
                        case.name,
                        errors[0]
                    );
                }
            }
        }
    }

    #[test]
    fn add_rejects_a_reserved_profile_name() {
        let temp = TempDir::new().unwrap();
        let config = Config {
            decks_dir: Some(temp.path().join("decks")),
            ..Config::default()
        };
        let args = ProfileAddArgs {
            name: "add".to_string(),
            decks: None,
            port: None,
            kids: false,
            adult: false,
        };

        assert!(add_in(temp.path(), &args, &config).is_err());
    }

    #[test]
    fn default_set_show_and_clear_round_trip_the_marker() {
        let temp = TempDir::new().unwrap();
        let dir = temp.path().join("profiles");
        fs::create_dir_all(&dir).unwrap();
        fs::write(config_path_in(&dir, "timmy"), "").unwrap();

        default_cmd_in(
            &dir,
            ProfileDefaultArgs {
                name: Some("timmy".to_string()),
                clear: false,
            },
        )
        .unwrap();
        assert_eq!(Some("timmy".to_string()), read_default_in(&dir).unwrap());

        default_cmd_in(
            &dir,
            ProfileDefaultArgs {
                name: None,
                clear: false,
            },
        )
        .unwrap();
        default_cmd_in(
            &dir,
            ProfileDefaultArgs {
                name: None,
                clear: true,
            },
        )
        .unwrap();
        assert_eq!(None, read_default_in(&dir).unwrap());
    }

    #[test]
    fn default_resolution_handles_absent_valid_and_missing_profiles() {
        let temp = TempDir::new().unwrap();
        let dir = temp.path().join("profiles");
        assert_eq!(None, resolve_default_in(&dir).unwrap());

        fs::create_dir_all(&dir).unwrap();
        fs::write(config_path_in(&dir, "timmy"), "").unwrap();
        fs::write(default_marker_in(&dir), "timmy\n").unwrap();
        assert_eq!(Some("timmy".to_string()), resolve_default_in(&dir).unwrap());

        fs::remove_file(config_path_in(&dir, "timmy")).unwrap();
        assert!(resolve_default_in(&dir).is_err());
    }

    #[test]
    fn removing_the_default_profile_deletes_the_marker() {
        let temp = TempDir::new().unwrap();
        let dir = temp.path().join("profiles");
        fs::create_dir_all(&dir).unwrap();
        fs::write(config_path_in(&dir, "timmy"), "").unwrap();
        fs::write(default_marker_in(&dir), "timmy\n").unwrap();

        remove_in(&dir, &temp.path().join("state"), "timmy", true).unwrap();

        assert_eq!(None, read_default_in(&dir).unwrap());
    }

    #[test]
    fn removing_another_profile_keeps_the_marker() {
        let temp = TempDir::new().unwrap();
        let dir = temp.path().join("profiles");
        fs::create_dir_all(&dir).unwrap();
        fs::write(config_path_in(&dir, "timmy"), "").unwrap();
        fs::write(config_path_in(&dir, "anna"), "").unwrap();
        fs::write(default_marker_in(&dir), "timmy\n").unwrap();

        remove_in(&dir, &temp.path().join("state"), "anna", true).unwrap();

        assert_eq!(Some("timmy".to_string()), read_default_in(&dir).unwrap());
    }

    #[test]
    fn the_first_profile_added_becomes_the_default() {
        let temp = TempDir::new().unwrap();
        let dir = temp.path().join("profiles");
        let decks = temp.path().join("timmy-decks");
        fs::create_dir_all(&decks).unwrap();
        let config = Config {
            decks_dir: Some(decks),
            ..Config::default()
        };
        let args = ProfileAddArgs {
            name: "timmy".to_string(),
            decks: None,
            port: None,
            kids: false,
            adult: false,
        };

        add_in(&dir, &args, &config).unwrap();

        assert_eq!(Some("timmy".to_string()), read_default_in(&dir).unwrap());
    }

    #[test]
    fn a_second_profile_added_does_not_change_the_default() {
        let temp = TempDir::new().unwrap();
        let dir = temp.path().join("profiles");
        let first_decks = temp.path().join("timmy-decks");
        let second_decks = temp.path().join("anna-decks");
        fs::create_dir_all(&first_decks).unwrap();
        fs::create_dir_all(&second_decks).unwrap();
        let config = Config::default();
        let first = ProfileAddArgs {
            name: "timmy".to_string(),
            decks: Some(first_decks),
            port: None,
            kids: false,
            adult: false,
        };
        let second = ProfileAddArgs {
            name: "anna".to_string(),
            decks: Some(second_decks),
            port: None,
            kids: false,
            adult: false,
        };

        add_in(&dir, &first, &config).unwrap();
        add_in(&dir, &second, &config).unwrap();

        assert_eq!(Some("timmy".to_string()), read_default_in(&dir).unwrap());
    }

    #[test]
    fn launch_all_plan_reads_each_profile_name_and_port_in_order() {
        let temp = TempDir::new().unwrap();
        let dir = temp.path().join("profiles");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            config_path_in(&dir, "timmy"),
            "decks_dir = \"/tmp/timmy\"\n[serve]\nport = 7002\n",
        )
        .unwrap();
        fs::write(
            config_path_in(&dir, "anna"),
            "decks_dir = \"/tmp/anna\"\n[serve]\nport = 7001\n",
        )
        .unwrap();
        fs::write(default_marker_in(&dir), "timmy\n").unwrap();

        assert_eq!(
            vec![("anna".to_string(), 7001), ("timmy".to_string(), 7002)],
            plan_launch_all(&dir).unwrap()
        );
    }

    #[test]
    fn launch_all_forwards_log_targets_before_the_profile_subcommand() {
        assert_eq!(
            vec!["--log", "http,select", "profile", "timmy"],
            launch_all_child_args(
                "timmy",
                &[alix::log::Target::Http, alix::log::Target::Select]
            )
        );
        assert_eq!(
            vec!["profile", "timmy"],
            launch_all_child_args("timmy", &[])
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_finished_child_reports_only_what_the_operator_needs() {
        use std::os::unix::process::ExitStatusExt;

        // A clean exit says nothing.
        let ok = std::process::ExitStatus::from_raw(0);
        assert_eq!(None, child_outcome("work", Ok(ok)));

        // A failing exit names the profile and the status.
        let bad = std::process::ExitStatus::from_raw(1 << 8);
        let message = child_outcome("work", Ok(bad)).expect("a failed child is reported");
        assert!(message.contains("work"), "{message}");
        assert!(message.contains("exited with"), "{message}");

        // A wait that itself failed is reported differently, never silently.
        let broken = child_outcome("work", Err(std::io::Error::other("no child")))
            .expect("a broken wait is reported");
        assert!(broken.contains("could not wait"), "{broken}");
        assert!(broken.contains("no child"), "{broken}");
    }
}
