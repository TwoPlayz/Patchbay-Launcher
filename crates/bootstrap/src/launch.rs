//! Finds out what to start: the `--patchbay=<instance>` argument and the instance's launch file.
//!
//! The argument carries only an instance *name*, never a path. Web pages can open
//! `steam://run/...` links with arguments, so a path on the command line would let a link choose
//! which DLL gets loaded into the game. The name is looked up in the user's own Patchbay folder.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

const ARGUMENT: &str = "--patchbay=";

/// Optional file next to `version.dll` with a `home=<path>` line, for a moved Patchbay folder.
pub const HOME_FILE: &str = "patchbay.ini";

/// What the launcher wrote to `<home>\launch\<instance>.ini` before starting the game.
#[derive(Debug, PartialEq, Eq)]
pub struct LaunchFile {
    /// Full path of `patchbay_loader.dll`.
    pub loader: PathBuf,
    /// Full path of the JSON plan the loader reads.
    pub plan: PathBuf,
}

/// The instance name from the command line, if this is a modded launch.
pub fn instance_argument(args: impl Iterator<Item = OsString>) -> Option<String> {
    args.skip(1)
        .filter_map(|arg| arg.into_string().ok())
        .find_map(|arg| arg.strip_prefix(ARGUMENT).map(str::to_owned))
        .filter(|name| is_instance_name(name))
}

/// Lower-case letters, digits, `-` and `_`, at most 64 characters: safe as a file name.
pub fn is_instance_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'))
}

/// The Patchbay data folder: `home=` from `patchbay.ini`, else `%LOCALAPPDATA%\Patchbay`.
pub fn home_folder(home_file: Option<&str>, local_app_data: Option<&OsStr>) -> Option<PathBuf> {
    let configured = home_file
        .and_then(|text| value(text, "home"))
        .map(PathBuf::from)
        .filter(|path| path.is_absolute());
    configured.or_else(|| {
        local_app_data
            .map(Path::new)
            .filter(|path| path.is_absolute())
            .map(|path| path.join("Patchbay"))
    })
}

impl LaunchFile {
    pub fn path(home: &Path, instance: &str) -> PathBuf {
        home.join("launch").join(format!("{instance}.ini"))
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let path = |key: &str| {
            let path = PathBuf::from(
                value(text, key).ok_or_else(|| format!("the launch file has no `{key}` line"))?,
            );
            if path.is_absolute() {
                Ok(path)
            } else {
                Err(format!("`{key}` in the launch file is not a full path"))
            }
        };
        Ok(Self {
            loader: path("loader")?,
            plan: path("plan")?,
        })
    }
}

/// Value of the first `key=value` line. Blank lines and `#` comments are ignored.
fn value<'t>(text: &'t str, key: &str) -> Option<&'t str> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .find_map(|line| {
            if line.starts_with('#') {
                return None;
            }
            let (name, value) = line.split_once('=')?;
            (name.trim() == key && !value.trim().is_empty()).then(|| value.trim())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argument(args: &[&str]) -> Option<String> {
        instance_argument(args.iter().map(OsString::from))
    }

    #[test]
    fn plain_launch_is_vanilla() {
        assert_eq!(argument(&["StageTour.exe"]), None);
        assert_eq!(argument(&["StageTour.exe", "-screen-width", "1920"]), None);
    }

    #[test]
    fn the_program_name_is_not_an_argument() {
        assert_eq!(argument(&["--patchbay=default"]), None);
    }

    #[test]
    fn instance_names_are_accepted() {
        assert_eq!(
            argument(&["g.exe", "--patchbay=default"]).as_deref(),
            Some("default")
        );
        assert_eq!(
            argument(&["g.exe", "-x", "--patchbay=co-op_2"]).as_deref(),
            Some("co-op_2")
        );
    }

    #[test]
    fn paths_and_odd_names_are_refused() {
        for bad in [
            "--patchbay=",
            "--patchbay=..",
            "--patchbay=..\\evil",
            "--patchbay=\\\\server\\share",
            "--patchbay=C:\\x",
            "--patchbay=a/b",
            "--patchbay=Default",
            "--patchbay=con.txt",
        ] {
            assert_eq!(argument(&["g.exe", bad]), None, "{bad}");
        }
        assert!(!is_instance_name(&"a".repeat(65)));
    }

    #[test]
    fn home_prefers_the_ini_and_falls_back_to_local_app_data() {
        let local = OsStr::new("C:\\Users\\me\\AppData\\Local");
        assert_eq!(
            home_folder(None, Some(local)),
            Some(PathBuf::from("C:\\Users\\me\\AppData\\Local\\Patchbay"))
        );
        assert_eq!(
            home_folder(
                Some("# moved\r\nhome = D:\\Mods\\Patchbay\r\n"),
                Some(local)
            ),
            Some(PathBuf::from("D:\\Mods\\Patchbay"))
        );
        assert_eq!(
            home_folder(Some("home=relative"), Some(local)),
            Some(PathBuf::from("C:\\Users\\me\\AppData\\Local\\Patchbay"))
        );
        assert_eq!(home_folder(None, None), None);
    }

    #[test]
    fn launch_file_needs_two_full_paths() {
        let parsed = LaunchFile::parse("loader=C:\\a\\l.dll\nplan=C:\\b\\plan.json\n").unwrap();
        assert_eq!(parsed.loader, PathBuf::from("C:\\a\\l.dll"));
        assert_eq!(parsed.plan, PathBuf::from("C:\\b\\plan.json"));
        assert!(
            LaunchFile::parse("loader=C:\\a\\l.dll")
                .unwrap_err()
                .contains("`plan`")
        );
        assert!(
            LaunchFile::parse("loader=l.dll\nplan=C:\\p")
                .unwrap_err()
                .contains("full path")
        );
    }
}
