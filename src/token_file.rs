use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
};

use serde::Deserialize;

const TOKENS_FOLDER: &str = "tokens";
const TOKEN_CHARS: usize = 32;

#[derive(Debug, thiserror::Error)]
pub enum TokenFileError {
    #[error("cannot use the token file {}", path.display())]
    Unreadable { path: PathBuf, source: io::Error },
    // Carries no parse error: its text would quote the secret.
    #[error("the token file {} does not hold a valid token", path.display())]
    Malformed { path: PathBuf },
    #[error("the token file {} is accessible to other users", path.display())]
    Exposed { path: PathBuf },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TokenDocument {
    token: String,
}

pub fn data_folder() -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", "alix").map(|dirs| dirs.data_dir().to_path_buf())
}

pub fn token_file_in(data_folder: &Path, profile: &str) -> PathBuf {
    data_folder.join(TOKENS_FOLDER).join(profile)
}

pub fn load_or_mint_token_in(data_folder: &Path, profile: &str) -> Result<String, TokenFileError> {
    match read_token_in(data_folder, profile)? {
        Some(token) => Ok(token),
        None => mint_token_file(data_folder, profile),
    }
}

pub fn read_token_in(data_folder: &Path, profile: &str) -> Result<Option<String>, TokenFileError> {
    let path = token_file_in(data_folder, profile);
    let metadata = match fs::metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(TokenFileError::Unreadable { path, source }),
    };
    if metadata.is_file() && grants_group_or_other(&metadata) {
        return Err(TokenFileError::Exposed { path });
    }
    match fs::read(&path) {
        Ok(content) => match parse_token(&content) {
            Some(token) => Ok(Some(token)),
            None => Err(TokenFileError::Malformed { path }),
        },
        Err(source) => Err(TokenFileError::Unreadable { path, source }),
    }
}

pub fn every_token_in(data_folder: &Path) -> Result<Vec<String>, TokenFileError> {
    let folder = data_folder.join(TOKENS_FOLDER);
    let unreadable = |source| TokenFileError::Unreadable {
        path: folder.clone(),
        source,
    };
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => return Err(unreadable(source)),
    };
    let mut tokens = Vec::new();
    for entry in entries {
        let entry = entry.map_err(unreadable)?;
        let Some(profile) = entry.file_name().to_str().map(str::to_string) else {
            return Err(TokenFileError::Malformed { path: entry.path() });
        };
        tokens.extend(read_token_in(data_folder, &profile)?);
    }
    Ok(tokens)
}

fn mint_token_file(data_folder: &Path, profile: &str) -> Result<String, TokenFileError> {
    let path = token_file_in(data_folder, profile);
    let unreadable = |source| TokenFileError::Unreadable {
        path: path.clone(),
        source,
    };
    fs::create_dir_all(data_folder.join(TOKENS_FOLDER)).map_err(unreadable)?;
    let token = mint_token().map_err(unreadable)?;
    let mut file = match create_private(&path) {
        Ok(file) => file,
        Err(source) => {
            return read_token_in(data_folder, profile)?.ok_or_else(|| unreadable(source));
        }
    };
    file.write_all(format!("token = \"{token}\"\n").as_bytes())
        .map_err(unreadable)?;
    Ok(token)
}

fn mint_token() -> io::Result<String> {
    let mut bytes = [0u8; TOKEN_CHARS / 2];
    getrandom::getrandom(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn create_private(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

fn parse_token(content: &[u8]) -> Option<String> {
    let document: TokenDocument = toml::from_slice(content).ok()?;
    is_valid_token(&document.token).then_some(document.token)
}

fn is_valid_token(token: &str) -> bool {
    token.len() == TOKEN_CHARS
        && token
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn grants_group_or_other(metadata: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o077 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        false
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    const PROFILE: &str = "work-1";
    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    fn plant(data_folder: &Path, content: &[u8]) -> PathBuf {
        let path = token_file_in(data_folder, PROFILE);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        #[cfg(unix)]
        set_mode(&path, 0o600);
        path
    }

    #[cfg(unix)]
    fn set_mode(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[cfg(unix)]
    fn mode_of(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn assert_text_names_the_path(error: &TokenFileError, path: &Path, case: &str) {
        let shown = error.to_string();
        let path = path.display().to_string();
        assert!(shown.contains(&path), "{case}: {shown}");
        assert!(!shown.contains(['\n', '\r']), "{case}: {shown:?}");
        assert!(!shown.ends_with('.'), "{case}: {shown}");
        // `Debug` for a path doubles the backslashes of a Windows one.
        #[cfg(unix)]
        assert!(format!("{error:?}").contains(&path), "{case}: {error:?}");
    }

    fn both_errors(data_folder: &Path) -> [TokenFileError; 2] {
        [
            read_token_in(data_folder, PROFILE).expect_err("read must fail"),
            load_or_mint_token_in(data_folder, PROFILE).expect_err("load must fail"),
        ]
    }

    #[test]
    fn the_token_file_sits_under_tokens_with_the_profile_as_its_whole_name() {
        assert_eq!(
            Path::new("data").join("tokens").join("work-1"),
            token_file_in(Path::new("data"), "work-1")
        );
    }

    #[test]
    fn reading_where_no_token_file_exists_returns_none_and_creates_nothing() {
        let scratch = tempfile::tempdir().unwrap();
        let missing = scratch.path().join("missing");
        assert_eq!(None, read_token_in(&missing, PROFILE).unwrap());
        assert!(!missing.exists(), "the data folder was created");
        assert_eq!(None, read_token_in(scratch.path(), PROFILE).unwrap());
        assert_eq!(0, fs::read_dir(scratch.path()).unwrap().count());
        fs::create_dir(scratch.path().join("tokens")).unwrap();
        assert_eq!(None, read_token_in(scratch.path(), PROFILE).unwrap());
    }

    #[test]
    fn a_minted_token_is_written_once_and_every_later_call_returns_it() {
        let scratch = tempfile::tempdir().unwrap();
        let folder = scratch.path().join("not").join("yet");
        let token = load_or_mint_token_in(&folder, PROFILE).unwrap();
        assert_eq!(32, token.len(), "{token}");
        assert!(
            token.bytes().all(|b| b"0123456789abcdef".contains(&b)),
            "{token}"
        );
        let path = token_file_in(&folder, PROFILE);
        assert_eq!(
            format!("token = \"{token}\"\n"),
            fs::read_to_string(&path).unwrap()
        );
        #[cfg(unix)]
        assert_eq!(0o600, mode_of(&path));
        assert_eq!(
            Some(token.as_str()),
            read_token_in(&folder, PROFILE).unwrap().as_deref()
        );
        assert_eq!(token, load_or_mint_token_in(&folder, PROFILE).unwrap());
        assert_eq!(
            vec![path],
            fs::read_dir(folder.join("tokens"))
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .collect::<Vec<_>>(),
            "only the token file is created"
        );
    }

    #[test]
    fn two_profiles_get_independent_tokens() {
        let scratch = tempfile::tempdir().unwrap();
        let first = load_or_mint_token_in(scratch.path(), "one").unwrap();
        let second = load_or_mint_token_in(scratch.path(), "two").unwrap();
        assert_ne!(first, second);
        assert_eq!(Some(first), read_token_in(scratch.path(), "one").unwrap());
        assert_eq!(Some(second), read_token_in(scratch.path(), "two").unwrap());
    }

    #[test]
    fn a_valid_handwritten_file_is_returned_and_left_as_it_is() {
        for content in [
            format!("token = \"{TOKEN}\"\n"),
            format!("token = \"{TOKEN}\""),
            format!("token = \"{TOKEN}\"\r\n"),
            format!("# mine\n\n  token='{TOKEN}'\n\n"),
        ] {
            let scratch = tempfile::tempdir().unwrap();
            let path = plant(scratch.path(), content.as_bytes());
            assert_eq!(
                Some(TOKEN),
                read_token_in(scratch.path(), PROFILE).unwrap().as_deref(),
                "{content:?}"
            );
            assert_eq!(
                TOKEN,
                load_or_mint_token_in(scratch.path(), PROFILE).unwrap(),
                "{content:?}"
            );
            assert_eq!(content.as_bytes(), fs::read(&path).unwrap());
        }
    }

    #[test]
    fn invalid_content_is_malformed_never_rewritten_and_never_repeated() {
        const PLANTED: &str = "zebra-quartz-marmalade";
        let mut not_utf8 = format!("token = \"{TOKEN}\"\n# ").into_bytes();
        not_utf8.push(0xff);
        let short = &TOKEN[1..];
        let cases: Vec<(&str, Vec<u8>)> = vec![
            ("empty", Vec::new()),
            ("not toml", format!("{PLANTED} {TOKEN}").into()),
            ("31 characters", format!("token = \"{short}\"").into()),
            ("33 characters", format!("token = \"{TOKEN}0\"").into()),
            (
                "uppercase",
                format!("token = \"{}\"", TOKEN.to_uppercase()).into(),
            ),
            ("not hex", format!("token = \"{short}g\"").into()),
            ("planted value", format!("token = \"{PLANTED}\"").into()),
            (
                "second key",
                format!("token = \"{TOKEN}\"\nversion = 1\n").into(),
            ),
            (
                "planted key",
                format!("token = \"{TOKEN}\"\n{PLANTED} = 1\n").into(),
            ),
            ("number", b"token = 12345678901234567".to_vec()),
            ("array", format!("token = [\"{TOKEN}\"]").into()),
            ("other case", format!("Token = \"{TOKEN}\"").into()),
            ("in a table", format!("[a]\ntoken = \"{TOKEN}\"").into()),
            ("no token key", b"# nothing here\n".to_vec()),
            ("not utf-8", not_utf8),
        ];
        for (case, content) in cases {
            let scratch = tempfile::tempdir().unwrap();
            let path = plant(scratch.path(), &content);
            for error in both_errors(scratch.path()) {
                assert!(
                    matches!(&error, TokenFileError::Malformed { path: named } if *named == path),
                    "{case}: {error:?}"
                );
                assert_text_names_the_path(&error, &path, case);
                for text in [error.to_string(), format!("{error:?}")] {
                    assert!(!text.contains(PLANTED), "{case}: {text}");
                    assert!(!text.contains(short), "{case}: {text}");
                }
            }
            assert_eq!(content, fs::read(&path).unwrap(), "{case}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_mode_that_grants_group_or_other_anything_is_exposed_whatever_the_content() {
        let valid = format!("token = \"{TOKEN}\"\n");
        for mode in [0o644, 0o640, 0o620, 0o610, 0o604, 0o602, 0o601] {
            for content in [valid.as_str(), "junk"] {
                let scratch = tempfile::tempdir().unwrap();
                let path = plant(scratch.path(), content.as_bytes());
                set_mode(&path, mode);
                let case = format!("{mode:o} {content:?}");
                for error in both_errors(scratch.path()) {
                    assert!(
                        matches!(&error, TokenFileError::Exposed { path: named } if *named == path),
                        "{case}: {error:?}"
                    );
                    assert_text_names_the_path(&error, &path, &case);
                }
                assert_eq!(content.as_bytes(), fs::read(&path).unwrap(), "{case}");
                assert_eq!(mode, mode_of(&path), "{case}");
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_mode_that_grants_only_the_owner_passes_and_is_kept() {
        for mode in [0o600, 0o400, 0o700] {
            let scratch = tempfile::tempdir().unwrap();
            let path = plant(scratch.path(), format!("token = \"{TOKEN}\"\n").as_bytes());
            set_mode(&path, mode);
            assert_eq!(
                TOKEN,
                load_or_mint_token_in(scratch.path(), PROFILE).unwrap(),
                "{mode:o}"
            );
            assert_eq!(mode, mode_of(&path));
        }
    }

    #[test]
    fn a_folder_in_place_of_the_file_is_unreadable() {
        let scratch = tempfile::tempdir().unwrap();
        let path = token_file_in(scratch.path(), PROFILE);
        fs::create_dir_all(&path).unwrap();
        #[cfg(unix)]
        set_mode(&path, 0o755);
        for error in both_errors(scratch.path()) {
            assert!(
                matches!(&error, TokenFileError::Unreadable { path: named, .. } if *named == path),
                "{error:?}"
            );
            assert_text_names_the_path(&error, &path, "folder");
        }
        assert!(path.is_dir());
    }

    #[test]
    fn a_regular_file_in_place_of_a_folder_above_is_unreadable() {
        let scratch = tempfile::tempdir().unwrap();
        let blocked_data = scratch.path().join("blocked-data");
        fs::write(&blocked_data, "in the way").unwrap();
        let blocked_tokens = scratch.path().join("blocked-tokens");
        fs::create_dir(&blocked_tokens).unwrap();
        fs::write(blocked_tokens.join("tokens"), "in the way").unwrap();

        for folder in [&blocked_data, &blocked_tokens] {
            let path = token_file_in(folder, PROFILE);
            let case = folder.display().to_string();
            let error = load_or_mint_token_in(folder, PROFILE).unwrap_err();
            assert!(
                matches!(&error, TokenFileError::Unreadable { path: named, .. } if *named == path),
                "{case}: {error:?}"
            );
            assert_text_names_the_path(&error, &path, &case);
            // Windows reports this lookup as a missing path.
            #[cfg(unix)]
            assert!(
                matches!(
                    read_token_in(folder, PROFILE),
                    Err(TokenFileError::Unreadable { .. })
                ),
                "{case}: a blocked lookup is not a missing file"
            );
        }
        assert_eq!("in the way", fs::read_to_string(&blocked_data).unwrap());
    }

    #[test]
    fn minting_onto_an_existing_file_returns_what_the_file_holds() {
        let scratch = tempfile::tempdir().unwrap();
        let content = format!("token = \"{TOKEN}\"\n");
        let path = plant(scratch.path(), content.as_bytes());
        assert_eq!(TOKEN, mint_token_file(scratch.path(), PROFILE).unwrap());
        assert_eq!(content, fs::read_to_string(&path).unwrap());
        fs::write(&path, "junk").unwrap();
        assert!(matches!(
            mint_token_file(scratch.path(), PROFILE),
            Err(TokenFileError::Malformed { .. })
        ));
        assert_eq!("junk", fs::read_to_string(&path).unwrap());
    }
}
