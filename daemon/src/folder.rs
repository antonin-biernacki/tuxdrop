//! The receive folder.
//!
//! The daemon's sandbox lets it write to one folder only, so the folder is
//! checked and opened before the daemon starts, outside the sandbox:
//! `tuxdrop-daemon --prepare`, run by `tuxdrop-prepare.service`, resolves
//! the folder set and points `$XDG_RUNTIME_DIR/tuxdrop/folder` at it. The
//! daemon's unit mounts the target of that link at
//! `$XDG_RUNTIME_DIR/tuxdrop-receive` (`BindPaths=`), the only folder it can
//! write to, and the daemon can't move the link. When the setting
//! changes, the daemon restarts once idle, so that this runs again.

use std::io;
use std::path::{Component, Path, PathBuf};

use gio::prelude::*;
use tuxdrop_common::DOWNLOAD_DIR;
use tuxdrop_common::i18n::gettext;

/// Under `$XDG_RUNTIME_DIR`: the directory `tuxdrop-prepare.service` keeps.
const RUNTIME_DIR: &str = "tuxdrop";
/// The link to the folder.
const LINK: &str = "folder";
/// Under `$XDG_RUNTIME_DIR`: where the daemon's unit mounts the folder,
/// the home folder being hidden from the daemon.
const MOUNT: &str = "tuxdrop-receive";
/// The setting the folder was resolved from.
const SETTING: &str = "folder-setting";
/// Why the setting was not used, when it was not.
const PROBLEM: &str = "folder-problem";

/// The folder the daemon receives into, for its lifetime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    pub path: PathBuf,
    /// The `receive-folder` setting this comes from.
    pub setting: String,
    /// Why the setting was not used, as a sentence: the folder is then
    /// `~/TuxDrop`.
    pub problem: Option<String>,
}

/// `tuxdrop-daemon --prepare`: checks the folder set, creates it if needed,
/// and points the link at it, or at `~/TuxDrop` if it can't be used. Then
/// bookmarks it in the sidebar of Files, and gives `~/TuxDrop` its icon.
pub fn prepare(state_dir: &Path) -> Result<(), String> {
    let home = home()?;
    let setting = crate::settings::open()
        .map(|s| s.string("receive-folder").to_string())
        .unwrap_or_default();
    let folder = resolve(&setting, &home);
    if let Some(problem) = &folder.problem {
        tracing::warn!("{problem} Receiving into the default folder.");
    }
    let dir = runtime_dir()?;
    write(&dir, &folder).map_err(|e| format!("cannot write to {}: {e}", dir.display()))?;
    tracing::info!("receiving into {}", folder.path.display());
    crate::bookmark::update(&folder.path, state_dir);
    let default = home.join(DOWNLOAD_DIR);
    if default.is_dir() {
        set_folder_icon(&default);
    }
    Ok(())
}

/// Gives `~/TuxDrop` TuxDrop's folder icon in Files, as Downloads or Music
/// have theirs, through GIO's metadata. A folder the user picked keeps its
/// own icon.
fn set_folder_icon(path: &Path) {
    use gio::prelude::*;
    let name = format!("{}-folder", tuxdrop_common::APP_ID);
    let result = gio::File::for_path(path).set_attribute_string(
        "metadata::custom-icon-name",
        &name,
        gio::FileQueryInfoFlags::NONE,
        gio::Cancellable::NONE,
    );
    if let Err(e) = result {
        tracing::debug!("cannot set the icon of {}: {e}", path.display());
    }
}

/// The folder `--prepare` chose. Without it, as when the daemon runs by
/// hand, `~/TuxDrop`.
pub fn load() -> Result<Folder, String> {
    let home = home()?;
    let prepared = runtime_dir().ok().and_then(|dir| {
        let path = std::fs::read_link(dir.join(LINK)).ok()?;
        let setting = std::fs::read_to_string(dir.join(SETTING)).unwrap_or_default();
        let problem = std::fs::read_to_string(dir.join(PROBLEM)).ok();
        Some(Folder {
            path,
            setting,
            problem,
        })
    });
    Ok(prepared.unwrap_or_else(|| Folder {
        path: home.join(DOWNLOAD_DIR),
        setting: String::new(),
        problem: None,
    }))
}

impl Folder {
    /// Where the daemon writes into the folder: its mount in the sandbox,
    /// else the folder itself, as when the daemon runs by hand.
    pub fn written(&self) -> PathBuf {
        std::env::var_os("XDG_RUNTIME_DIR")
            .map(|d| PathBuf::from(d).join(MOUNT))
            .filter(|mount| mount.is_dir())
            .unwrap_or_else(|| self.path.clone())
    }
}

/// The folder for `setting`, created if needed, or `~/TuxDrop` with the
/// reason.
fn resolve(setting: &str, home: &Path) -> Folder {
    let default = home.join(DOWNLOAD_DIR);
    let create_default = || {
        // The daemon's unit fails to start if the folder is missing.
        if let Err(e) = std::fs::create_dir_all(&default) {
            tracing::warn!("cannot create {}: {e}", default.display());
        }
    };
    let chosen = if setting.is_empty() {
        create_default();
        Ok(default.clone())
    } else {
        check(setting, home)
    };
    match chosen {
        Ok(path) => Folder {
            path,
            setting: setting.into(),
            problem: None,
        },
        Err(problem) => {
            create_default();
            Folder {
                path: default,
                setting: setting.into(),
                // TRANSLATORS: "~/.config is in a hidden folder."
                problem: Some(
                    gettext("{folder} {problem}.")
                        .replace("{folder}", setting)
                        .replace("{problem}", &problem),
                ),
            }
        }
    }
}

/// A folder in the home directory, not the home directory itself, and not
/// hidden: never `~/.config` or `~/.ssh`, which the daemon could then
/// write to. Created if it doesn't exist. Returns its real path, links
/// resolved.
fn check(setting: &str, home: &Path) -> Result<PathBuf, String> {
    let path = Path::new(setting);
    if !path.is_absolute() {
        return Err(gettext("is not an absolute path"));
    }
    check_place(path, home)?;
    std::fs::create_dir_all(path)
        .map_err(|e| gettext("cannot be created: {error}").replace("{error}", &e.to_string()))?;
    // A link could lead anywhere: check where it really is.
    let real = path
        .canonicalize()
        .map_err(|e| gettext("cannot be opened: {error}").replace("{error}", &e.to_string()))?;
    let real_home = home.canonicalize().unwrap_or_else(|_| home.into());
    check_place(&real, &real_home)?;
    if !real.is_dir() {
        return Err(gettext("is not a folder"));
    }
    writable(&real)
        .map_err(|e| gettext("is not writable: {error}").replace("{error}", &e.to_string()))?;
    Ok(real)
}

fn check_place(path: &Path, home: &Path) -> Result<(), String> {
    let Ok(inside) = path.strip_prefix(home) else {
        return Err(gettext("is not in the home folder"));
    };
    let mut parts = 0;
    for part in inside.components() {
        match part {
            Component::Normal(name) if !name.to_string_lossy().starts_with('.') => parts += 1,
            Component::Normal(_) => return Err(gettext("is in a hidden folder")),
            _ => return Err(gettext("is not a plain path")),
        }
    }
    if parts == 0 {
        return Err(gettext("is the home folder itself"));
    }
    Ok(())
}

/// Creates and removes a file, as receiving will.
fn writable(dir: &Path) -> io::Result<()> {
    let probe = dir.join(format!(".tuxdrop-check-{}", std::process::id()));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)?;
    std::fs::remove_file(probe)
}

/// Replaces the link and the files next to it, each in one step.
fn write(dir: &Path, folder: &Folder) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let link = dir.join(format!("{LINK}.new"));
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(&folder.path, &link)?;
    std::fs::rename(&link, dir.join(LINK))?;
    replace(&dir.join(SETTING), Some(&folder.setting))?;
    replace(&dir.join(PROBLEM), folder.problem.as_deref())
}

fn replace(path: &Path, text: Option<&str>) -> io::Result<()> {
    let Some(text) = text else {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    };
    let new = path.with_extension("new");
    std::fs::write(&new, text)?;
    std::fs::rename(new, path)
}

fn home() -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| "HOME is not set".into())
}

fn runtime_dir() -> Result<PathBuf, String> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(|d| PathBuf::from(d).join(RUNTIME_DIR))
        .ok_or_else(|| "XDG_RUNTIME_DIR is not set".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_must_be_a_plain_folder_in_home() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path().canonicalize().unwrap();
        let ok = home.join("Pictures/AirDrop");
        assert_eq!(check(ok.to_str().unwrap(), &home), Ok(ok.clone()));
        assert!(ok.is_dir());
        for bad in [
            "relative/path".to_string(),
            home.display().to_string(),
            format!("{}/", home.display()),
            format!("{}/.config", home.display()),
            format!("{}/.ssh/keys", home.display()),
            format!("{}/Pictures/../.config", home.display()),
            "/tmp".to_string(),
            "/etc/x".to_string(),
        ] {
            assert!(check(&bad, &home).is_err(), "{bad} was accepted");
        }
    }

    #[test]
    fn links_are_followed_before_checking() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path().canonicalize().unwrap();
        std::fs::create_dir(home.join(".secret")).unwrap();
        std::os::unix::fs::symlink(home.join(".secret"), home.join("Open")).unwrap();
        assert!(check(home.join("Open").to_str().unwrap(), &home).is_err());
        std::fs::create_dir(home.join("Real")).unwrap();
        std::os::unix::fs::symlink(home.join("Real"), home.join("Alias")).unwrap();
        assert_eq!(
            check(home.join("Alias").to_str().unwrap(), &home),
            Ok(home.join("Real"))
        );
    }

    #[test]
    fn a_file_is_not_a_folder() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path().canonicalize().unwrap();
        std::fs::write(home.join("notes.txt"), b"x").unwrap();
        assert!(check(home.join("notes.txt").to_str().unwrap(), &home).is_err());
    }

    #[test]
    fn the_default_folder_is_created() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path().canonicalize().unwrap();
        let folder = resolve("", &home);
        assert_eq!(folder.path, home.join(DOWNLOAD_DIR));
        assert_eq!(folder.problem, None);
        assert!(home.join(DOWNLOAD_DIR).is_dir());
    }

    #[test]
    fn a_bad_setting_falls_back_to_the_default() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path().canonicalize().unwrap();
        let folder = resolve("/etc", &home);
        assert_eq!(folder.path, home.join(DOWNLOAD_DIR));
        assert_eq!(
            folder.problem.as_deref(),
            Some("/etc is not in the home folder.")
        );
        assert_eq!(folder.setting, "/etc");
        assert!(home.join(DOWNLOAD_DIR).is_dir());
        let folder = resolve("", &home);
        assert_eq!(folder.path, home.join(DOWNLOAD_DIR));
        assert_eq!(folder.problem, None);
    }

    #[test]
    fn the_link_and_its_notes_are_written_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let folder = Folder {
            path: "/home/someone/Pictures".into(),
            setting: "/home/someone/Pictures".into(),
            problem: None,
        };
        write(dir.path(), &folder).unwrap();
        write(dir.path(), &folder).unwrap();
        assert_eq!(
            std::fs::read_link(dir.path().join(LINK)).unwrap(),
            folder.path
        );
        assert!(!dir.path().join(PROBLEM).exists());
        let failed = Folder {
            problem: Some("is not writable".into()),
            ..folder
        };
        write(dir.path(), &failed).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join(PROBLEM)).unwrap(),
            "is not writable"
        );
    }
}
