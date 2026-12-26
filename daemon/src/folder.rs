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
use std::os::unix::fs::MetadataExt;
use std::os::unix::io::AsRawFd;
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
/// The folder's device and inode, as checked, which the mount must have.
const ID: &str = "folder-id";

/// The folder the daemon receives into, for its lifetime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    pub path: PathBuf,
    /// The `receive-folder` setting this comes from.
    pub setting: String,
    /// Why the setting was not used, as a sentence: the folder is then the
    /// default one.
    pub problem: Option<String>,
    /// The device and inode `--prepare` checked, `dev:ino`.
    pub id: Option<String>,
}

/// `tuxdrop-daemon --prepare`: checks the folder set, creates it if needed,
/// and points the link at it, or at the default folder if it can't be used.
/// Then bookmarks it in the sidebar of Files, and gives `~/TuxDrop` its icon.
pub fn prepare(state_dir: &Path, old_state_dir: &Path) -> Result<(), String> {
    let home = home()?;
    let setting = crate::settings::open()
        .map(|s| s.string("receive-folder").to_string())
        .unwrap_or_default();
    let folder = resolve(&setting, &downloads(&home), &home)?;
    if let Some(problem) = &folder.problem {
        tracing::warn!("{problem} Receiving into the default folder.");
    }
    let dir = runtime_dir()?;
    write(&dir, &folder).map_err(|e| format!("cannot write to {}: {e}", dir.display()))?;
    tracing::info!("receiving into {}", folder.path.display());
    crate::bookmark::update(&folder.path, state_dir, old_state_dir);
    let fallback = home.join(DOWNLOAD_DIR);
    if folder.path == fallback {
        set_folder_icon(&fallback);
    }
    Ok(())
}

/// The user's Downloads folder, whose name depends on the language: where
/// received files go when no folder is set.
pub fn downloads(home: &Path) -> PathBuf {
    gio::glib::user_special_dir(gio::glib::UserDirectory::Downloads)
        .unwrap_or_else(|| home.join("Downloads"))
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
/// hand, the Downloads folder.
pub fn load() -> Result<Folder, String> {
    let home = home()?;
    let prepared = runtime_dir().ok().and_then(|dir| {
        let path = std::fs::read_link(dir.join(LINK)).ok()?;
        let setting = std::fs::read_to_string(dir.join(SETTING)).unwrap_or_default();
        let problem = std::fs::read_to_string(dir.join(PROBLEM)).ok();
        let id = std::fs::read_to_string(dir.join(ID)).ok();
        Some(Folder {
            path,
            setting,
            problem,
            id,
        })
    });
    Ok(prepared.unwrap_or_else(|| Folder {
        path: downloads(&home),
        setting: String::new(),
        problem: None,
        id: None,
    }))
}

impl Folder {
    /// Where the daemon writes into the folder: its mount in the sandbox,
    /// else the folder itself, as when the daemon runs by hand or in the
    /// reduced sandbox, which mounts nothing.
    pub fn written(&self) -> PathBuf {
        if crate::sandbox::Sandbox::current() == crate::sandbox::Sandbox::Reduced {
            return self.path.clone();
        }
        std::env::var_os("XDG_RUNTIME_DIR")
            .map(|d| PathBuf::from(d).join(MOUNT))
            .filter(|mount| mount.is_dir())
            .unwrap_or_else(|| self.path.clone())
    }

    /// Checks that the folder mounted is the one `--prepare` checked: the
    /// folder could have been swapped for a link to another one in between,
    /// as systemd mounts the target of the link when the daemon starts.
    pub fn check_mount(&self) -> Result<(), String> {
        let written = self.written();
        let Some(id) = &self.id else {
            return Ok(());
        };
        if written == self.path {
            return Ok(());
        }
        let meta = std::fs::metadata(&written)
            .map_err(|e| format!("cannot open {}: {e}", written.display()))?;
        if id_of(&meta) != *id {
            return Err(format!(
                "{} changed after it was checked: starting again",
                self.path.display()
            ));
        }
        Ok(())
    }
}

fn id_of(meta: &std::fs::Metadata) -> String {
    format!("{}:{}", meta.dev(), meta.ino())
}

/// The folder for `setting`, created if needed, or the default one with the
/// reason: `downloads`, or `~/TuxDrop` where that can't be used, as when it
/// is a link to another disk. Fails only when `~/TuxDrop` can't be used
/// either.
fn resolve(setting: &str, downloads: &Path, home: &Path) -> Result<Folder, String> {
    let fallback = home.join(DOWNLOAD_DIR);
    let default = || {
        check(downloads, home).or_else(|problem| {
            tracing::warn!("{} {problem}.", downloads.display());
            check(&fallback, home)
        })
    };
    let (chosen, problem) = if setting.is_empty() {
        (default(), None)
    } else {
        match check(setting, home) {
            Ok(chosen) => (Ok(chosen), None),
            Err(problem) => (default(), Some(problem)),
        }
    };
    let (path, id) = chosen.map_err(|e| format!("{} {e}", fallback.display()))?;
    Ok(Folder {
        path,
        setting: setting.into(),
        // TRANSLATORS: "~/.config is in a hidden folder."
        problem: problem.map(|problem| {
            gettext("{folder} {problem}.")
                .replace("{folder}", setting)
                .replace("{problem}", &problem)
        }),
        id: Some(id),
    })
}

/// A folder in the home directory, not the home directory itself, and not
/// hidden: never `~/.config` or `~/.ssh`, which the daemon could then
/// write to. Created if it doesn't exist. Returns its real path, links
/// resolved, and its id.
fn check(path: impl AsRef<Path>, home: &Path) -> Result<(PathBuf, String), String> {
    let path = path.as_ref();
    if !path.is_absolute() {
        return Err(gettext("is not an absolute path"));
    }
    check_place(path, home)?;
    let real_home = home.canonicalize().unwrap_or_else(|_| home.into());
    create(path, &real_home)?;
    // A link could lead anywhere: check where it really is.
    let real = path
        .canonicalize()
        .map_err(|e| gettext("cannot be opened: {error}").replace("{error}", &e.to_string()))?;
    check_place(&real, &real_home)?;
    // Then the folder itself, open: what is checked is what is noted.
    let dir = std::fs::File::open(&real)
        .map_err(|e| gettext("cannot be opened: {error}").replace("{error}", &e.to_string()))?;
    let meta = dir
        .metadata()
        .map_err(|e| gettext("cannot be opened: {error}").replace("{error}", &e.to_string()))?;
    if !meta.is_dir() {
        return Err(gettext("is not a folder"));
    }
    let real = std::fs::read_link(format!("/proc/self/fd/{}", dir.as_raw_fd()))
        .map_err(|e| gettext("cannot be opened: {error}").replace("{error}", &e.to_string()))?;
    check_place(&real, &real_home)?;
    writable(&real)
        .map_err(|e| gettext("is not writable: {error}").replace("{error}", &e.to_string()))?;
    Ok((real, id_of(&meta)))
}

/// Creates the folders of `path` that are missing, one at a time, in the
/// real place of the longest part that exists, once that place is checked:
/// a link in the path never makes a folder elsewhere.
fn create(path: &Path, real_home: &Path) -> Result<(), String> {
    let mut existing = path;
    let mut missing = Vec::new();
    while !existing.exists() {
        let (Some(name), Some(parent)) = (existing.file_name(), existing.parent()) else {
            return Err(gettext("is not a plain path"));
        };
        missing.push(name);
        existing = parent;
    }
    if missing.is_empty() {
        return Ok(());
    }
    let cannot =
        |e: io::Error| gettext("cannot be created: {error}").replace("{error}", &e.to_string());
    let mut real = existing.canonicalize().map_err(cannot)?;
    if real != real_home {
        check_place(&real, real_home)?;
    }
    for name in missing.into_iter().rev() {
        real.push(name);
        match std::fs::create_dir(&real) {
            Ok(()) => {}
            // Made meanwhile: only a folder will do, not a link.
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                let meta = std::fs::symlink_metadata(&real).map_err(cannot)?;
                if !meta.is_dir() {
                    return Err(cannot(e));
                }
            }
            Err(e) => return Err(cannot(e)),
        }
    }
    Ok(())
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
    replace(&dir.join(PROBLEM), folder.problem.as_deref())?;
    replace(&dir.join(ID), folder.id.as_deref())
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
        assert_eq!(check(&ok, &home).map(|c| c.0), Ok(ok.clone()));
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
            check(home.join("Alias"), &home).map(|c| c.0),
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
        let folder = resolve("", &home.join("Downloads"), &home).unwrap();
        assert_eq!(folder.path, home.join("Downloads"));
        assert_eq!(folder.problem, None);
        assert!(home.join("Downloads").is_dir());
    }

    #[test]
    fn a_bad_setting_falls_back_to_the_default() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path().canonicalize().unwrap();
        let folder = resolve("/etc", &home.join("Downloads"), &home).unwrap();
        assert_eq!(folder.path, home.join("Downloads"));
        assert_eq!(
            folder.problem.as_deref(),
            Some("/etc is not in the home folder.")
        );
        assert_eq!(folder.setting, "/etc");
        assert!(home.join("Downloads").is_dir());
        let folder = resolve("", &home.join("Downloads"), &home).unwrap();
        assert_eq!(folder.path, home.join("Downloads"));
        assert_eq!(folder.problem, None);
    }

    #[test]
    fn the_link_and_its_notes_are_written_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let folder = Folder {
            path: "/home/someone/Pictures".into(),
            setting: "/home/someone/Pictures".into(),
            problem: None,
            id: Some("1:2".into()),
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

    #[test]
    fn a_link_in_the_path_never_makes_a_folder_elsewhere() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path().canonicalize().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::create_dir(home.join(".ssh")).unwrap();
        std::os::unix::fs::symlink(home.join(".ssh"), home.join("LinkSsh")).unwrap();
        std::os::unix::fs::symlink(outside.path(), home.join("LinkOut")).unwrap();
        // A link to a folder that doesn't exist yet.
        std::os::unix::fs::symlink(home.join(".ssh/new"), home.join("Dangling")).unwrap();
        assert!(check(home.join("LinkSsh/authorized_keys"), &home).is_err());
        assert!(check(home.join("LinkOut/x/y"), &home).is_err());
        assert!(check(home.join("Dangling/z"), &home).is_err());
        assert!(!home.join(".ssh/authorized_keys").exists());
        assert!(!home.join(".ssh/new").exists());
        assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
    }

    #[test]
    fn the_default_folder_is_checked_too() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path().canonicalize().unwrap();
        let link = |to: &str, from: &str| {
            let _ = std::fs::remove_file(home.join(from));
            std::os::unix::fs::symlink(home.join(to), home.join(from)).unwrap();
        };
        std::fs::create_dir(home.join(".ssh")).unwrap();
        link(".ssh", "Downloads");
        link(".ssh", DOWNLOAD_DIR);
        assert!(resolve("", &home.join("Downloads"), &home).is_err());
        assert!(resolve("/etc", &home.join("Downloads"), &home).is_err());
        // A link to a folder that is fine is followed.
        std::fs::create_dir(home.join("Pictures")).unwrap();
        link("Pictures", "Downloads");
        let folder = resolve("", &home.join("Downloads"), &home).unwrap();
        assert_eq!(folder.path, home.join("Pictures"));
    }

    #[test]
    fn without_a_usable_downloads_folder_files_go_to_tuxdrop() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path().canonicalize().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), home.join("Downloads")).unwrap();
        // On another disk, or turned off, which is the home folder.
        for downloads in [home.join("Downloads"), home.clone()] {
            let folder = resolve("", &downloads, &home).unwrap();
            assert_eq!(folder.path, home.join(DOWNLOAD_DIR));
            assert_eq!(folder.problem, None);
        }
    }

    #[test]
    fn the_mount_must_be_the_folder_checked() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path().canonicalize().unwrap();
        let folder = resolve("", &home.join("Downloads"), &home).unwrap();
        let meta = std::fs::metadata(&folder.path).unwrap();
        assert_eq!(folder.id, Some(id_of(&meta)));
        let other = tempfile::tempdir().unwrap();
        assert_ne!(
            id_of(&std::fs::metadata(other.path()).unwrap()),
            id_of(&meta)
        );
    }
}
