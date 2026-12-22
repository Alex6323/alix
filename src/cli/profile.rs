use std::{
    collections::BTreeSet,
    env, fs,
    io::{BufRead, IsTerminal, Write},
    path::{Path, PathBuf},
    process::Command,
};

use alix::config::{Audience, Config, ProfileFolder, validate_profile_name};
use anyhow::{Context, Result, bail};

use crate::{
    LaunchArgs, ProfileAddArgs, ProfileCommand, ProfileDefaultArgs,
    common::{absolute_decks_root, ask_decks_root, ask_profile_name, confirm},
};

pub(crate) fn profiles_dir() -> Result<PathBuf> {
    alix::config::profiles_dir().context("cannot determine the alix config directory")
}

pub(crate) fn config_path_in(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.toml"))
}

pub(crate) fn default_marker_in(dir: &Path) -> PathBuf {
    dir.join("default")
}

pub(crate) fn run(cmd: ProfileCommand, launch: LaunchArgs) -> Result<()> {
    match cmd {
        ProfileCommand::Add(args) => add(args),
        ProfileCommand::List => list(),
        ProfileCommand::Rename(args) => rename(&args.old, &args.new),
        ProfileCommand::Remove(args) => remove(&args.name, args.yes),
        ProfileCommand::Pair(args) => pair(&args.name),
        ProfileCommand::Default(args) => default_cmd(args),
        ProfileCommand::Launch(args) => launch_named(args, launch),
    }
}

fn add(args: ProfileAddArgs) -> Result<()> {
    let interactive = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    let mut input = std::io::BufReader::new(std::io::stdin().lock());
    let mut output = std::io::stderr().lock();
    let config_folder = profiles_dir()?
        .parent()
        .context("cannot determine the alix config directory")?
        .to_path_buf();
    let (name, decks_root) = profile_add_identity(
        args.name,
        args.decks_root,
        interactive,
        &mut input,
        &mut output,
        |name| validate_profile_before_root(&config_folder, name, args.port),
    )?;
    create_profile_in(&config_folder, &name, &decks_root, args.kids, args.port)?;
    let path = config_path_in(&config_folder.join("profiles"), &name);
    println!("wrote profile `{name}` to {}", path.display());
    Ok(())
}

fn profile_add_identity(
    name: Option<String>,
    decks_root: Option<PathBuf>,
    interactive: bool,
    input: &mut dyn BufRead,
    output: &mut dyn Write,
    before_root: impl FnOnce(&str) -> Result<()>,
) -> Result<(String, PathBuf)> {
    if !interactive && (name.is_none() || decks_root.is_none()) {
        bail!("a name and `--decks-root` are required when no terminal is attached");
    }
    let name = match name {
        Some(name) => name,
        None => ask_profile_name(input, output)?,
    };
    validate_profile_name(&name)?;
    before_root(&name)?;
    let decks_root = match decks_root {
        Some(root) => root,
        None => ask_decks_root(input, output, None)?,
    };
    Ok((name, decks_root))
}

fn validate_profile_before_root(config_folder: &Path, name: &str, port: Option<u16>) -> Result<()> {
    validate_profile_name(name)?;
    let path = config_path_in(&config_folder.join("profiles"), name);
    if is_present(&path)? {
        bail!("profile `{name}` already exists; remove it first");
    }
    if let Some(port) = port
        && let Some((profile, _)) = profile_ports_in(config_folder)?
            .into_iter()
            .find(|(_, held)| *held == port)
    {
        bail!("port {port} is already used by profile `{profile}`");
    }
    Ok(())
}

pub(crate) fn create_profile_in(
    config_folder: &Path,
    name: &str,
    decks_root: &Path,
    kids: bool,
    port: Option<u16>,
) -> Result<()> {
    create_profile_at_profiles_dir(
        &config_folder.join("profiles"),
        name,
        decks_root,
        kids,
        port,
    )
}

fn create_profile_at_profiles_dir(
    dir: &Path,
    name: &str,
    decks_root: &Path,
    kids: bool,
    port: Option<u16>,
) -> Result<()> {
    let config_folder = dir.parent().unwrap_or(dir);
    validate_profile_before_root(config_folder, name, port)?;
    let path = config_path_in(dir, name);
    let port = match port {
        Some(port) => port,
        None => free_port_in(config_folder)?,
    };
    let decks_root = absolute_decks_root(decks_root)?;
    alix::config::refuse_workspace_as_decks_root(&decks_root)?;
    let decks = decks_root
        .to_str()
        .context("the decks root is not valid UTF-8")?;
    let mut folders = profile_folders_in(dir)?;
    folders.push(ProfileFolder {
        name: name.to_string(),
        folder: decks_root.clone(),
    });
    if let Some(conflict) = alix::config::profile_folder_conflicts(&folders)?
        .into_iter()
        .find(|conflict| conflict.second.name == name)
    {
        bail!(
            "profile `{}` already serves `{}`, which overlaps this decks root",
            conflict.first.name,
            conflict.first.folder.display()
        );
    }
    let marker = default_marker_in(dir);
    let becomes_default = !is_present(&marker)?;
    fs::create_dir_all(&decks_root)
        .with_context(|| format!("cannot create {}", decks_root.display()))?;
    let audience = if kids { "kids" } else { "adult" };
    let toml =
        format!("decks_root = {decks:?}\n\n[serve]\nport = {port}\naudience = \"{audience}\"\n");

    fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    write_atomic(&path, &toml)?;
    if becomes_default {
        write_atomic(&marker, &format!("{name}\n")).with_context(|| {
            format!(
                "profile `{name}` is added, but it is not the default; run `alix profile default {name}`"
            )
        })?;
    }
    Ok(())
}

#[cfg(test)]
fn add_in(dir: &Path, args: &ProfileAddArgs, config: &Config) -> Result<()> {
    let _ = config;
    let name = args.name.as_deref().context("a profile name is required")?;
    let decks_root = args
        .decks_root
        .clone()
        .context("a decks root is required")?;
    create_profile_at_profiles_dir(dir, name, &decks_root, args.kids, args.port)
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
    let default = read_default_in(&dir)?;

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
    let probes: Vec<(u16, &str)> = rows
        .iter()
        .map(|row| (row.port, row.name.as_str()))
        .collect();
    let running = alix::server_probe::running_flags(&probes);
    println!(
        "  {:<name_width$}  {:<6}  {:>5}  {:<7}  {:<decks_width$}  config",
        "name", "flavor", "port", "state", "decks"
    );
    for (row, running) in rows.into_iter().zip(running) {
        let audience = match row.audience {
            Audience::Adult => "adult",
            Audience::Kids => "kids",
        };
        let mark = if default.as_deref() == Some(row.name.as_str()) {
            '*'
        } else {
            ' '
        };
        let state = if running { "running" } else { "stopped" };
        println!(
            "{mark} {:<name_width$}  {audience:<6}  {:>5}  {state:<7}  {:<decks_width$}  {}",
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
        let config_folder = dir.parent().unwrap_or(dir);
        let selection = alix::config::select_profile_in(config_folder, Some(&name), None)?;
        let config = selection.config;
        let decks = selection.decks_root;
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
    if !is_present(dir)? {
        return Ok(Vec::new());
    }
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))? {
        let path = entry?.path();
        if path
            .extension()
            .is_some_and(|extension| extension == "toml")
            && is_file(&path)?
        {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

fn profile_ports_in(config_folder: &Path) -> Result<Vec<(String, u16)>> {
    let mut ports = Vec::new();
    for path in profile_paths_in(&config_folder.join("profiles"))? {
        let name = path
            .file_stem()
            .and_then(|name| name.to_str())
            .context("a profile filename is not valid UTF-8")?
            .to_string();
        let config = Config::load_profile_in(config_folder, &name)?;
        ports.push((name, config.serve.port));
    }
    Ok(ports)
}

fn free_port_in(config_folder: &Path) -> Result<u16> {
    let held: BTreeSet<_> = profile_ports_in(config_folder)?
        .into_iter()
        .map(|(_, port)| port)
        .collect();
    (Config::default().serve.port..=u16::MAX)
        .find(|port| !held.contains(port))
        .context("no free profile port remains")
}

pub(crate) fn profile_folders_in(dir: &Path) -> Result<Vec<ProfileFolder>> {
    let mut folders = Vec::new();
    for path in profile_paths_in(dir)? {
        let name = path
            .file_stem()
            .and_then(|name| name.to_str())
            .context("a profile filename is not valid UTF-8")?
            .to_string();
        let config_folder = dir.parent().unwrap_or(dir);
        let selection = alix::config::select_profile_in(config_folder, Some(&name), None)?;
        let folder = selection.decks_root;
        folders.push(ProfileFolder { name, folder });
    }
    Ok(folders)
}

pub(crate) fn profile_folders_for_diagnosis_in(
    dir: &Path,
) -> Result<(Vec<ProfileFolder>, Vec<String>)> {
    alix::config::profile_folders_for_diagnosis_in(dir.parent().unwrap_or(dir))
}

fn remove(name: &str, yes: bool) -> Result<()> {
    let dir = profiles_dir()?;
    let data_root =
        alix::tutorial::data_root().context("cannot determine the alix data directory")?;
    let data_folder =
        alix::token_file::data_folder().context("cannot determine the alix data directory")?;
    remove_in(&dir, &data_root, &data_folder, name, yes)
}

fn rename(old: &str, new: &str) -> Result<()> {
    let profiles = profiles_dir()?;
    let config_folder = profiles
        .parent()
        .context("cannot determine the alix config directory")?;
    let state_folder =
        alix::tutorial::data_root().context("cannot determine the alix data directory")?;
    let data_folder =
        alix::token_file::data_folder().context("cannot determine the alix data directory")?;
    rename_in(config_folder, &state_folder, &data_folder, old, new)?;
    println!("renamed profile `{old}` to `{new}`");
    Ok(())
}

fn rename_in(
    config_folder: &Path,
    state_folder: &Path,
    data_folder: &Path,
    old: &str,
    new: &str,
) -> Result<()> {
    validate_profile_name(old)?;
    validate_profile_name(new)?;
    let profiles = config_folder.join("profiles");
    let source = profile_paths_in(&profiles)?
        .into_iter()
        .find(|path| path.file_stem().and_then(|name| name.to_str()) == Some(old))
        .with_context(|| {
            format!(
                "no profile `{old}` (looked in {})",
                config_path_in(&profiles, old).display()
            )
        })?;
    let destination = config_path_in(&profiles, new);
    if is_present(&destination)? {
        bail!("profile `{new}` already exists");
    }
    let token_file = alix::token_file::token_file_in(data_folder, old);
    let renamed_token_file = alix::token_file::token_file_in(data_folder, new);
    if is_present(&renamed_token_file)? {
        bail!(
            "the token file {} already exists",
            renamed_token_file.display()
        );
    }
    let has_token_file = is_present(&token_file)?;
    let tutorial = alix::tutorial::base_dir(state_folder, old);
    let has_tutorial = is_present(&tutorial)?;
    let renames_default = read_default_in(&profiles)?.as_deref() == Some(old);

    fs::rename(&source, &destination).with_context(|| {
        format!(
            "cannot rename {} to {}",
            source.display(),
            destination.display()
        )
    })?;

    if has_tutorial {
        let renamed_tutorial = alix::tutorial::base_dir(state_folder, new);
        fs::rename(&tutorial, &renamed_tutorial).with_context(|| {
            format!(
                "cannot rename {} to {}",
                tutorial.display(),
                renamed_tutorial.display()
            )
        })?;
    }

    if renames_default {
        write_atomic(&default_marker_in(&profiles), &format!("{new}\n"))?;
    }

    if has_token_file {
        fs::rename(&token_file, &renamed_token_file).with_context(|| {
            format!(
                "profile `{old}` is renamed to `{new}`, but its token file {} could not be \
                 moved to {}",
                token_file.display(),
                renamed_token_file.display()
            )
        })?;
    }
    Ok(())
}

fn remove_in(
    dir: &Path,
    data_root: &Path,
    data_folder: &Path,
    name: &str,
    yes: bool,
) -> Result<()> {
    validate_profile_name(name)?;
    let path = config_path_in(dir, name);
    if !is_present(&path)? {
        bail!("no profile `{name}` (looked in {})", path.display());
    }
    let removes_default = read_default_in(dir)?.as_deref() == Some(name);
    let tutorial = alix::tutorial::base_dir(data_root, name);
    let has_tutorial = is_present(&tutorial)?;
    let token_file = alix::token_file::token_file_in(data_folder, name);
    let has_token_file = is_present(&token_file)?;
    if !confirm(
        &format!("Delete profile `{name}`, its tutorial progress and its token file?"),
        yes,
    )? {
        return Ok(());
    }
    if has_tutorial {
        fs::remove_dir_all(&tutorial)
            .with_context(|| format!("cannot remove {}", tutorial.display()))?;
    }
    if has_token_file {
        fs::remove_file(&token_file)
            .with_context(|| format!("cannot remove {}", token_file.display()))?;
    }
    fs::remove_file(&path).with_context(|| format!("cannot remove {}", path.display()))?;
    if removes_default {
        let marker = default_marker_in(dir);
        fs::remove_file(&marker).with_context(|| format!("cannot remove {}", marker.display()))?;
    }
    println!("removed profile `{name}`");
    Ok(())
}

fn pair(name: &str) -> Result<()> {
    validate_profile_name(name)?;
    let config_folder = profiles_dir()?
        .parent()
        .context("cannot determine the alix config directory")?
        .to_path_buf();
    let port = alix::config::select_profile_in(&config_folder, Some(name), None)?
        .config
        .serve
        .port;
    let data_folder =
        alix::token_file::data_folder().context("cannot determine the alix data directory")?;
    let Some(token) = alix::token_file::read_token_in(&data_folder, name)? else {
        bail!("profile `{name}` has no token yet; start it once");
    };
    let running = alix::server_probe::is_running(port, name);
    let mut out = std::io::stdout().lock();
    write_pair(
        &mut out,
        name,
        port,
        crate::launch::local_lan_ip(),
        &token,
        running,
    )
    .and_then(|()| out.flush())
    .context("cannot print the pairing block")
}

pub(crate) fn write_pair(
    out: &mut dyn Write,
    name: &str,
    port: u16,
    lan_ip: Option<std::net::IpAddr>,
    token: &str,
    running: bool,
) -> std::io::Result<()> {
    crate::launch::write_pairing_block(out, port, lan_ip, token)?;
    if !running {
        writeln!(
            out,
            "profile `{name}` is not running; start it with `alix profile {name}`"
        )?;
    }
    Ok(())
}

fn default_cmd(args: ProfileDefaultArgs) -> Result<()> {
    let dir = profiles_dir()?;
    default_cmd_in(&dir, args)
}

fn default_cmd_in(dir: &Path, args: ProfileDefaultArgs) -> Result<()> {
    let marker = default_marker_in(dir);
    if args.clear {
        if is_present(&marker)? {
            fs::remove_file(&marker)
                .with_context(|| format!("cannot remove {}", marker.display()))?;
        }
        println!("default profile cleared");
        return Ok(());
    }

    if let Some(name) = args.name {
        validate_profile_name(&name)?;
        let path = config_path_in(dir, &name);
        if !is_present(&path)? {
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
    if !is_present(&marker)? {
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

fn is_present(path: &Path) -> Result<bool> {
    path.try_exists()
        .with_context(|| format!("cannot check whether {} exists", path.display()))
}

fn is_file(path: &Path) -> Result<bool> {
    match fs::metadata(path) {
        Ok(metadata) => Ok(metadata.is_file()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("cannot check {}", path.display())),
    }
}

fn write_atomic(path: &Path, contents: &str) -> Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, contents).with_context(|| format!("cannot write {}", path.display()))?;
    fs::rename(&tmp, path).with_context(|| format!("cannot write {}", path.display()))
}

fn launch_named(args: Vec<String>, launch: LaunchArgs) -> Result<()> {
    if args.len() != 1 {
        bail!("unknown profile command `{}`", args.join(" "));
    }
    launch_profile_with_args(&args[0], launch)
}

pub(crate) fn launch_profile_with_args(name: &str, launch: LaunchArgs) -> Result<()> {
    validate_profile_name(name)?;
    let config_folder = profiles_dir()?
        .parent()
        .context("cannot determine the alix config directory")?
        .to_path_buf();
    let selection = alix::config::select_profile_in(&config_folder, Some(name), None)?;
    crate::launch::launch(launch, selection)
}

pub(crate) fn launch_all(local: bool, log: &[alix::log::Target]) -> Result<()> {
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
    let host = if local {
        "127.0.0.1".to_string()
    } else {
        crate::launch::local_lan_ip()
            .map(|ip| ip.to_string())
            .unwrap_or_else(|| "<this-machine's-IP>".to_string())
    };
    let executable = env::current_exe().context("cannot determine the alix executable")?;
    let mut children = Vec::new();
    for (name, port) in plan {
        println!("{name:<name_width$} -> http://{host}:{port}");
        // Never drive this from a test: under a test harness `current_exe` is
        // the test binary and `profile` reads as a name filter, so each child
        // re-runs the spawning test and the machine forks until it dies.
        match Command::new(&executable)
            .args(launch_all_child_args(&name, local, log))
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

fn launch_all_child_args(name: &str, local: bool, log: &[alix::log::Target]) -> Vec<String> {
    let mut args = Vec::new();
    if local {
        args.push("--local".into());
    }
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
        let config_folder = dir
            .parent()
            .context("cannot determine the config directory")?;
        let config = Config::load_profile_in(config_folder, &name)?;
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
    fn profile_add_asks_exactly_for_the_missing_answers() {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("decks");

        let mut output = Vec::new();
        let answers = format!("study\n{}\n", root.display());
        let result = profile_add_identity(
            None,
            None,
            true,
            &mut answers.as_bytes(),
            &mut output,
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(("study".to_string(), root.clone()), result);
        assert_eq!(
            "Profile name: Decks root: ",
            String::from_utf8(output).unwrap()
        );

        let mut output = Vec::new();
        let answer = format!("{}\n", root.display());
        let result = profile_add_identity(
            Some("study".to_string()),
            None,
            true,
            &mut answer.as_bytes(),
            &mut output,
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(("study".to_string(), root.clone()), result);
        assert_eq!("Decks root: ", String::from_utf8(output).unwrap());

        let mut output = Vec::new();
        let result = profile_add_identity(
            None,
            Some(root.clone()),
            true,
            &mut "study\n".as_bytes(),
            &mut output,
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(("study".to_string(), root), result);
        assert_eq!("Profile name: ", String::from_utf8(output).unwrap());
    }

    #[test]
    fn a_reserved_interactive_name_is_refused_before_the_root_question() {
        let mut output = Vec::new();
        let error = profile_add_identity(
            Some("rename".to_string()),
            None,
            true,
            &mut "".as_bytes(),
            &mut output,
            |_| Ok(()),
        )
        .unwrap_err()
        .to_string();

        assert!(error.contains("reserved"), "{error}");
        assert!(output.is_empty(), "{}", String::from_utf8_lossy(&output));
    }

    #[cfg(unix)]
    #[test]
    fn a_non_utf8_root_is_refused_before_the_folder_is_created() {
        use std::{
            ffi::OsString,
            os::unix::ffi::{OsStrExt, OsStringExt},
        };

        let temp = TempDir::new().unwrap();
        let profiles = temp.path().join("profiles");
        let mut bytes = temp.path().as_os_str().as_bytes().to_vec();
        bytes.extend_from_slice(b"/decks-\xff");
        let root = PathBuf::from(OsString::from_vec(bytes));
        let args = ProfileAddArgs {
            name: Some("main".to_string()),
            decks_root: Some(root.clone()),
            port: None,
            kids: false,
        };

        let error = add_in(&profiles, &args, &Config::default())
            .unwrap_err()
            .to_string();

        assert!(error.contains("not valid UTF-8"), "{error}");
        assert!(!root.exists(), "{} was created", root.display());
        assert!(!config_path_in(&profiles, "main").exists());
    }

    #[test]
    fn config_path_is_name_dot_toml_under_the_dir() {
        let dir = Path::new("/cfg/profiles");
        assert_eq!(dir.join("timmy.toml"), config_path_in(dir, "timmy"));
        assert_eq!(dir.join("default"), default_marker_in(dir));
    }

    #[test]
    fn profile_management_round_trips_configs_rows_and_removal() {
        let temp = TempDir::new().unwrap();
        let dir = temp.path().join("profiles");
        let decks = temp.path().join("timmy-decks");
        let config = Config {
            serve: ServeConfig {
                port: 9000,
                ..ServeConfig::default()
            },
            ..Config::default()
        };
        fs::create_dir_all(&decks).unwrap();
        let args = ProfileAddArgs {
            name: Some("timmy".to_string()),
            decks_root: Some(decks.clone()),
            port: Some(7002),
            kids: true,
        };

        add_in(&dir, &args, &config).unwrap();
        let path = config_path_in(&dir, "timmy");
        let loaded = Config::load_profile_in(temp.path(), "timmy").unwrap();
        assert_eq!(
            decks.clone(),
            alix::config::select_profile_in(temp.path(), Some("timmy"), None)
                .unwrap()
                .decks_root
        );
        assert_eq!(7002, loaded.serve.port);
        assert_eq!(Audience::Kids, loaded.serve.audience);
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
        remove_in(&dir, &data_root, &temp.path().join("data"), "timmy", true).unwrap();
        assert_eq!(
            (false, false, true),
            (path.exists(), own.exists(), other.exists()),
            "(profile config, own tutorial, other tutorial) after remove"
        );
        assert!(profile_rows_in(&dir).unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn profile_add_preserves_the_absolute_decks_root_spelling() {
        let temp = TempDir::new().unwrap();
        let profiles = temp.path().join("profiles");
        let real = temp.path().join("real-decks");
        let alias = temp.path().join("decks-alias");
        fs::create_dir_all(&real).unwrap();
        std::os::unix::fs::symlink(&real, &alias).unwrap();
        let args = ProfileAddArgs {
            name: Some("main".to_string()),
            decks_root: Some(alias.clone()),
            port: Some(7002),
            kids: false,
        };

        add_in(&profiles, &args, &Config::default()).unwrap();

        assert_eq!(
            alias,
            alix::config::select_profile_in(temp.path(), Some("main"), None)
                .unwrap()
                .decks_root
        );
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

        assert!(remove_in(&dir, &data_root, &temp.path().join("data"), "timmy", true).is_err());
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
                format!("decks_root = {:?}\n", existing.to_str().unwrap()),
            )
            .unwrap();
            let args = ProfileAddArgs {
                name: Some("bob".to_string()),
                decks_root: Some(candidate.clone()),
                port: None,
                kids: false,
            };

            let added = add_in(&profiles, &args, &Config::default());
            if case.overlaps {
                let error = added.unwrap_err().to_string();
                let expected = if candidate
                    .components()
                    .any(|component| component == std::path::Component::ParentDir)
                {
                    "a decks root cannot contain `..`".to_string()
                } else {
                    format!(
                        "profile `anna` already serves `{}`, which overlaps this decks root",
                        existing.display()
                    )
                };
                assert_eq!(
                    expected,
                    error,
                    "{} must reject profile pair anna={} bob={}",
                    case.name,
                    existing.display(),
                    candidate.display()
                );
                if !case.create_candidate {
                    assert!(
                        !candidate.exists(),
                        "{} must refuse before creating {}",
                        case.name,
                        candidate.display()
                    );
                }
                fs::write(
                    config_path_in(&profiles, "bob"),
                    format!("decks_root = {:?}\n", candidate.to_str().unwrap()),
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

            if candidate
                .components()
                .any(|component| component == std::path::Component::ParentDir)
            {
                assert_eq!(
                    vec![format!(
                        "profile `bob` in {}: a decks root cannot contain `..`",
                        config_path_in(&profiles, "bob").display()
                    )],
                    crate::doctor::profile_folder_errors(&profiles).unwrap(),
                    "{} doctor result",
                    case.name
                );
                continue;
            }
            let errors = crate::doctor::profile_folder_errors(&profiles).unwrap();
            let expected = case.overlaps.then(|| {
                format!(
                    "profiles `anna` and `bob` serve overlapping decks roots `{}` and `{}`",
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
                format!("decks_root = {:?}\n", folder.to_str().unwrap()),
            )
            .unwrap();
        }
        assert_eq!(
            vec![
                format!(
                    "profiles `anna` and `bob` serve overlapping decks roots `{}` and `{}`",
                    root.display(),
                    child.display()
                ),
                format!(
                    "profiles `anna` and `carol` serve overlapping decks roots `{}` and `{}`",
                    root.display(),
                    child.display()
                ),
                format!(
                    "profiles `bob` and `carol` serve overlapping decks roots `{}` and `{}`",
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
                format!("decks_root = {:?}\n", real.to_str().unwrap()),
            )
            .unwrap();
            let args = ProfileAddArgs {
                name: Some("bob".to_string()),
                decks_root: Some(alias.clone()),
                port: None,
                kids: false,
            };

            assert_eq!(
                format!(
                    "profile `anna` already serves `{}`, which overlaps this decks root",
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
                format!("decks_root = {:?}\n", alias.to_str().unwrap()),
            )
            .unwrap();
            assert_eq!(
                vec![format!(
                    "profiles `anna` and `bob` serve overlapping decks roots `{}` and `{}`",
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
                    format!("decks_root = {:?}\n", folder.to_str().unwrap()),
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
        let config = Config::default();
        let args = ProfileAddArgs {
            name: Some("add".to_string()),
            decks_root: Some(temp.path().join("decks")),
            port: None,
            kids: false,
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
    fn removing_the_default_profile_deletes_the_marker() {
        let temp = TempDir::new().unwrap();
        let dir = temp.path().join("profiles");
        fs::create_dir_all(&dir).unwrap();
        fs::write(config_path_in(&dir, "timmy"), "").unwrap();
        fs::write(default_marker_in(&dir), "timmy\n").unwrap();

        remove_in(
            &dir,
            &temp.path().join("state"),
            &temp.path().join("data"),
            "timmy",
            true,
        )
        .unwrap();

        assert_eq!(None, read_default_in(&dir).unwrap());
    }

    #[test]
    fn remove_deletes_only_its_own_token_file() {
        let temp = TempDir::new().unwrap();
        let dir = temp.path().join("profiles");
        fs::create_dir_all(&dir).unwrap();
        fs::write(config_path_in(&dir, "timmy"), "").unwrap();
        let data_folder = temp.path().join("data");
        let own = alix::token_file::token_file_in(&data_folder, "timmy");
        let other = alix::token_file::token_file_in(&data_folder, "anna");
        fs::create_dir_all(own.parent().unwrap()).unwrap();
        fs::write(&own, "token bytes\n").unwrap();
        fs::write(&other, "token bytes\n").unwrap();

        remove_in(
            &dir,
            &temp.path().join("state"),
            &data_folder,
            "timmy",
            true,
        )
        .unwrap();

        assert_eq!(
            (false, false, true),
            (
                config_path_in(&dir, "timmy").exists(),
                own.exists(),
                other.exists()
            ),
            "(profile file, own token file, other token file) after remove"
        );
    }

    #[test]
    fn remove_without_a_token_file_succeeds() {
        let temp = TempDir::new().unwrap();
        let dir = temp.path().join("profiles");
        fs::create_dir_all(&dir).unwrap();
        fs::write(config_path_in(&dir, "timmy"), "").unwrap();
        let data_folder = temp.path().join("data");
        fs::create_dir_all(data_folder.join("tokens")).unwrap();

        remove_in(
            &dir,
            &temp.path().join("state"),
            &data_folder,
            "timmy",
            true,
        )
        .unwrap();

        assert!(!config_path_in(&dir, "timmy").exists());
    }

    #[test]
    fn removing_another_profile_keeps_the_marker() {
        let temp = TempDir::new().unwrap();
        let dir = temp.path().join("profiles");
        fs::create_dir_all(&dir).unwrap();
        fs::write(config_path_in(&dir, "timmy"), "").unwrap();
        fs::write(config_path_in(&dir, "anna"), "").unwrap();
        fs::write(default_marker_in(&dir), "timmy\n").unwrap();

        remove_in(
            &dir,
            &temp.path().join("state"),
            &temp.path().join("data"),
            "anna",
            true,
        )
        .unwrap();

        assert_eq!(Some("timmy".to_string()), read_default_in(&dir).unwrap());
    }

    #[test]
    fn rename_moves_the_file_the_tutorial_folder_and_the_marker() {
        let temp = TempDir::new().unwrap();
        let config_folder = temp.path().join("config");
        let profiles = config_folder.join("profiles");
        fs::create_dir_all(&profiles).unwrap();
        fs::write(config_path_in(&profiles, "timmy"), "profile bytes\n").unwrap();
        fs::write(default_marker_in(&profiles), "timmy\n").unwrap();
        let state_folder = temp.path().join("state");
        let tutorial = alix::tutorial::base_dir(&state_folder, "timmy");
        fs::create_dir_all(&tutorial).unwrap();
        fs::write(tutorial.join("tutorial.md"), "tutorial bytes\n").unwrap();

        rename_in(
            &config_folder,
            &state_folder,
            &temp.path().join("data"),
            "timmy",
            "study",
        )
        .unwrap();

        assert!(!config_path_in(&profiles, "timmy").exists());
        assert_eq!(
            "profile bytes\n",
            fs::read_to_string(config_path_in(&profiles, "study")).unwrap()
        );
        assert!(!tutorial.exists());
        assert_eq!(
            "tutorial bytes\n",
            fs::read_to_string(
                alix::tutorial::base_dir(&state_folder, "study").join("tutorial.md")
            )
            .unwrap()
        );
        assert_eq!(
            Some("study".to_string()),
            read_default_in(&profiles).unwrap()
        );
    }

    fn renamed_profile_with_a_token_file(temp: &TempDir) -> (PathBuf, PathBuf) {
        let config_folder = temp.path().join("config");
        let profiles = config_folder.join("profiles");
        fs::create_dir_all(&profiles).unwrap();
        fs::write(config_path_in(&profiles, "timmy"), "timmy\n").unwrap();
        let data_folder = temp.path().join("data");
        let token_file = alix::token_file::token_file_in(&data_folder, "timmy");
        fs::create_dir_all(token_file.parent().unwrap()).unwrap();
        fs::write(&token_file, "token bytes\n").unwrap();
        (config_folder, data_folder)
    }

    #[test]
    fn rename_moves_the_token_file_with_the_profile() {
        let temp = TempDir::new().unwrap();
        let (config_folder, data_folder) = renamed_profile_with_a_token_file(&temp);

        rename_in(
            &config_folder,
            &temp.path().join("state"),
            &data_folder,
            "timmy",
            "study",
        )
        .unwrap();

        assert!(!alix::token_file::token_file_in(&data_folder, "timmy").exists());
        assert_eq!(
            "token bytes\n",
            fs::read_to_string(alix::token_file::token_file_in(&data_folder, "study")).unwrap()
        );
    }

    #[test]
    fn rename_onto_an_existing_token_file_is_refused_and_moves_nothing() {
        let temp = TempDir::new().unwrap();
        let (config_folder, data_folder) = renamed_profile_with_a_token_file(&temp);
        let taken = alix::token_file::token_file_in(&data_folder, "study");
        fs::write(&taken, "other bytes\n").unwrap();

        let error = rename_in(
            &config_folder,
            &temp.path().join("state"),
            &data_folder,
            "timmy",
            "study",
        )
        .unwrap_err()
        .to_string();

        assert!(error.contains(taken.to_str().unwrap()), "{error}");
        let profiles = config_folder.join("profiles");
        assert!(config_path_in(&profiles, "timmy").exists());
        assert!(!config_path_in(&profiles, "study").exists());
        assert_eq!(
            ("token bytes\n".to_string(), "other bytes\n".to_string()),
            (
                fs::read_to_string(alix::token_file::token_file_in(&data_folder, "timmy")).unwrap(),
                fs::read_to_string(&taken).unwrap(),
            )
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_token_file_that_cannot_move_leaves_the_profile_renamed_and_names_both_files() {
        use std::os::unix::fs::PermissionsExt;

        let temp = TempDir::new().unwrap();
        let (config_folder, data_folder) = renamed_profile_with_a_token_file(&temp);
        let tokens = alix::token_file::token_file_in(&data_folder, "timmy")
            .parent()
            .unwrap()
            .to_path_buf();
        fs::set_permissions(&tokens, fs::Permissions::from_mode(0o500)).unwrap();

        let result = rename_in(
            &config_folder,
            &temp.path().join("state"),
            &data_folder,
            "timmy",
            "study",
        );
        fs::set_permissions(&tokens, fs::Permissions::from_mode(0o700)).unwrap();

        let error = format!("{:#}", result.unwrap_err());
        let old = alix::token_file::token_file_in(&data_folder, "timmy");
        let new = alix::token_file::token_file_in(&data_folder, "study");
        assert!(
            error.contains("profile `timmy` is renamed to `study`")
                && error.contains(old.to_str().unwrap())
                && error.contains(new.to_str().unwrap()),
            "{error}"
        );
        let profiles = config_folder.join("profiles");
        assert!(config_path_in(&profiles, "study").exists());
        assert!(!config_path_in(&profiles, "timmy").exists());
        assert!(old.exists() && !new.exists());
    }

    #[test]
    fn rename_onto_an_existing_name_is_refused() {
        let temp = TempDir::new().unwrap();
        let config_folder = temp.path().join("config");
        let profiles = config_folder.join("profiles");
        fs::create_dir_all(&profiles).unwrap();
        fs::write(config_path_in(&profiles, "timmy"), "timmy\n").unwrap();
        fs::write(config_path_in(&profiles, "study"), "study\n").unwrap();

        let error = rename_in(
            &config_folder,
            &temp.path().join("state"),
            &temp.path().join("data"),
            "timmy",
            "study",
        )
        .unwrap_err()
        .to_string();

        assert!(error.contains("profile `study` already exists"), "{error}");
        assert_eq!(
            ("timmy\n".to_string(), "study\n".to_string()),
            (
                fs::read_to_string(config_path_in(&profiles, "timmy")).unwrap(),
                fs::read_to_string(config_path_in(&profiles, "study")).unwrap(),
            )
        );
    }

    #[test]
    fn rename_to_an_invalid_or_reserved_name_is_refused() {
        for name in ["bad/name", "rename"] {
            let temp = TempDir::new().unwrap();
            let config_folder = temp.path().join("config");
            let profiles = config_folder.join("profiles");
            fs::create_dir_all(&profiles).unwrap();
            fs::write(config_path_in(&profiles, "timmy"), "timmy\n").unwrap();

            let error = rename_in(
                &config_folder,
                &temp.path().join("state"),
                &temp.path().join("data"),
                "timmy",
                name,
            )
            .unwrap_err()
            .to_string();

            assert!(!error.is_empty(), "{name}");
            assert!(config_path_in(&profiles, "timmy").exists(), "{name}");
        }
    }

    #[test]
    fn rename_from_a_reserved_name_is_refused_and_moves_nothing() {
        let temp = TempDir::new().unwrap();
        let config_folder = temp.path().join("config");
        let profiles = config_folder.join("profiles");
        fs::create_dir_all(&profiles).unwrap();
        fs::write(config_path_in(&profiles, "rename"), "rename\n").unwrap();

        let error = rename_in(
            &config_folder,
            &temp.path().join("state"),
            &temp.path().join("data"),
            "rename",
            "study",
        )
        .unwrap_err()
        .to_string();

        assert!(error.contains("reserved"), "{error}");
        assert!(config_path_in(&profiles, "rename").exists());
        assert!(!config_path_in(&profiles, "study").exists());
    }

    #[test]
    fn rename_of_a_profile_that_is_not_the_default_keeps_the_marker() {
        let temp = TempDir::new().unwrap();
        let config_folder = temp.path().join("config");
        let profiles = config_folder.join("profiles");
        fs::create_dir_all(&profiles).unwrap();
        fs::write(config_path_in(&profiles, "timmy"), "timmy\n").unwrap();
        fs::write(config_path_in(&profiles, "anna"), "anna\n").unwrap();
        fs::write(default_marker_in(&profiles), "timmy\n").unwrap();

        rename_in(
            &config_folder,
            &temp.path().join("state"),
            &temp.path().join("data"),
            "anna",
            "study",
        )
        .unwrap();

        assert_eq!(
            Some("timmy".to_string()),
            read_default_in(&profiles).unwrap()
        );
        assert!(config_path_in(&profiles, "study").is_file());
        assert!(!config_path_in(&profiles, "anna").exists());
    }

    #[test]
    fn the_first_profile_added_becomes_the_default() {
        let temp = TempDir::new().unwrap();
        let dir = temp.path().join("profiles");
        let decks = temp.path().join("timmy-decks");
        fs::create_dir_all(&decks).unwrap();
        let config = Config::default();
        let args = ProfileAddArgs {
            name: Some("timmy".to_string()),
            decks_root: Some(decks),
            port: None,
            kids: false,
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
            name: Some("timmy".to_string()),
            decks_root: Some(first_decks),
            port: None,
            kids: false,
        };
        let second = ProfileAddArgs {
            name: Some("anna".to_string()),
            decks_root: Some(second_decks),
            port: None,
            kids: false,
        };

        add_in(&dir, &first, &config).unwrap();
        add_in(&dir, &second, &config).unwrap();

        assert_eq!(Some("timmy".to_string()), read_default_in(&dir).unwrap());
    }

    fn add_args(name: &str, decks_root: PathBuf, port: Option<u16>) -> ProfileAddArgs {
        ProfileAddArgs {
            name: Some(name.to_string()),
            decks_root: Some(decks_root),
            port,
            kids: false,
        }
    }

    #[test]
    fn two_profiles_added_without_a_port_get_different_ports() {
        let temp = TempDir::new().unwrap();
        let profiles = temp.path().join("profiles");
        let anna = add_args("anna", temp.path().join("anna-decks"), None);
        let bob = add_args("bob", temp.path().join("bob-decks"), None);

        add_in(&profiles, &anna, &Config::default()).unwrap();
        add_in(&profiles, &bob, &Config::default()).unwrap();

        assert_eq!(
            (7777, 7778),
            (
                Config::load_profile_in(temp.path(), "anna")
                    .unwrap()
                    .serve
                    .port,
                Config::load_profile_in(temp.path(), "bob")
                    .unwrap()
                    .serve
                    .port,
            )
        );
    }

    #[test]
    fn a_port_another_profile_holds_is_refused() {
        let temp = TempDir::new().unwrap();
        let profiles = temp.path().join("profiles");
        let anna = add_args("anna", temp.path().join("anna-decks"), Some(8123));
        let bob = add_args("bob", temp.path().join("bob-decks"), Some(8123));
        add_in(&profiles, &anna, &Config::default()).unwrap();

        let error = add_in(&profiles, &bob, &Config::default())
            .unwrap_err()
            .to_string();

        assert!(error.contains("8123"), "{error}");
        assert!(error.contains("anna"), "{error}");
        assert!(!config_path_in(&profiles, "bob").exists());
    }

    #[test]
    fn a_profile_file_without_a_port_key_holds_7777() {
        let temp = TempDir::new().unwrap();
        let profiles = temp.path().join("profiles");
        let anna_decks = temp.path().join("anna-decks");
        fs::create_dir_all(&profiles).unwrap();
        fs::create_dir_all(&anna_decks).unwrap();
        fs::write(
            config_path_in(&profiles, "anna"),
            format!("decks_root = {:?}\n", anna_decks.to_str().unwrap()),
        )
        .unwrap();
        let bob = add_args("bob", temp.path().join("bob-decks"), None);

        add_in(&profiles, &bob, &Config::default()).unwrap();

        assert_eq!(
            7778,
            Config::load_profile_in(temp.path(), "bob")
                .unwrap()
                .serve
                .port
        );
    }

    #[test]
    fn add_fails_while_another_profile_file_does_not_load() {
        let temp = TempDir::new().unwrap();
        let profiles = temp.path().join("profiles");
        fs::create_dir_all(&profiles).unwrap();
        fs::write(
            config_path_in(&profiles, "anna"),
            "decks_root = [not, a, path]\n",
        )
        .unwrap();
        let bob = add_args("bob", temp.path().join("bob-decks"), None);

        let error = add_in(&profiles, &bob, &Config::default())
            .unwrap_err()
            .to_string();

        assert!(error.contains("anna.toml"), "{error}");
        assert!(!config_path_in(&profiles, "bob").exists());
    }

    #[test]
    fn launch_all_plan_reads_each_profile_name_and_port_in_order() {
        let temp = TempDir::new().unwrap();
        let dir = temp.path().join("profiles");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            config_path_in(&dir, "timmy"),
            "decks_root = \"/tmp/timmy\"\n[serve]\nport = 7002\n",
        )
        .unwrap();
        fs::write(
            config_path_in(&dir, "anna"),
            "decks_root = \"/tmp/anna\"\n[serve]\nport = 7001\n",
        )
        .unwrap();
        fs::write(default_marker_in(&dir), "timmy\n").unwrap();

        assert_eq!(
            vec![("anna".to_string(), 7001), ("timmy".to_string(), 7002)],
            plan_launch_all(&dir).unwrap()
        );
    }

    #[test]
    fn launch_all_forwards_launch_flags_before_the_profile_subcommand() {
        assert_eq!(
            vec!["--local", "--log", "http,select", "profile", "timmy"],
            launch_all_child_args(
                "timmy",
                true,
                &[alix::log::Target::Http, alix::log::Target::Select]
            )
        );
        assert_eq!(
            vec!["profile", "timmy"],
            launch_all_child_args("timmy", false, &[])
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
