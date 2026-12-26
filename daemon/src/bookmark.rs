//! The receive folder's bookmark in the sidebar of Files (Nautilus): a line
//! of GTK's bookmarks file, `~/.config/gtk-3.0/bookmarks`.
//!
//! Written outside the daemon's sandbox: by `tuxdrop-daemon --prepare`
//! before each start, and by `tuxdrop-daemon --bookmark`, which the
//! settings window runs when `sidebar-bookmark` changes. Their own state
//! directory, `$XDG_STATE_HOME/tuxdrop-prepare`, keeps the bookmark TuxDrop
//! added, so that it follows the folder and only that line is ever changed.
//! A bookmark the user removed turns `sidebar-bookmark` off. The other lines
//! are left as they are.
//!
//! The daemon can't see that directory: what it writes must not decide
//! which line is changed, nor, through a link, which file is written.

use std::io::{self, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use gio::prelude::*;

/// In the state directory: the URI of the bookmark TuxDrop added, or
/// `NONE`.
const STATE: &str = "bookmark";

/// TuxDrop has no bookmark of its own: turned off, or the folder was
/// bookmarked already, by the user.
const NONE: &str = "none";

/// The setting that turns the bookmark on.
const KEY: &str = "sidebar-bookmark";

/// Bookmarks `folder` if the setting says so, moves the bookmark to it, or
/// removes it. The Downloads folder has its own place there, which is up to
/// the user. Failures are only logged: the bookmark is a convenience.
///
/// `old_state_dir` is the daemon's state directory, where 0.5's previews
/// kept the state: taken over only when it names `folder`.
pub fn update(folder: &Path, state_dir: &Path, old_state_dir: &Path) {
    let settings = crate::settings::open();
    let is_downloads = folder == crate::folder::downloads(&gio::glib::home_dir());
    let wanted = !is_downloads && settings.as_ref().is_none_or(|s| s.boolean(KEY));
    if let Err(e) = take_over(folder, state_dir, old_state_dir) {
        tracing::debug!("cannot take over the old bookmark state: {e}");
    }
    match try_update(folder, state_dir, wanted) {
        Ok(true) => {
            tracing::info!("the sidebar bookmark was removed: turning {KEY} off");
            if let Some(settings) = settings
                && settings.set_boolean(KEY, false).is_ok()
            {
                gio::Settings::sync();
            }
        }
        Ok(false) => {}
        Err(e) => tracing::warn!("cannot update the sidebar bookmark: {e}"),
    }
}

/// True when the user removed TuxDrop's bookmark.
fn try_update(folder: &Path, state_dir: &Path, wanted: bool) -> io::Result<bool> {
    let file = gio::glib::user_config_dir()
        .join("gtk-3.0")
        .join("bookmarks");
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let state_file = state_dir.join(STATE);
    let last = read_state(&state_file);
    let last = last.as_deref().filter(|l| l.starts_with("file://"));
    let uri = gio::File::for_path(folder).uri();
    let change = edit(&text, last, &uri, wanted);
    if let Some(new_text) = &change.text {
        std::fs::create_dir_all(file.parent().unwrap_or(Path::new("/")))?;
        replace(&file, new_text)?;
        tracing::info!("sidebar bookmark updated for {uri}");
    }
    if last.unwrap_or(NONE) != change.state {
        std::fs::create_dir_all(state_dir)?;
        replace(&state_file, &change.state)?;
    }
    Ok(change.removed)
}

/// Moves the state from the daemon's state directory, where it was before,
/// once: only when it is TuxDrop's bookmark of `folder`, so that whatever
/// the daemon wrote there can't point at another line.
fn take_over(folder: &Path, state_dir: &Path, old_state_dir: &Path) -> io::Result<()> {
    let old = old_state_dir.join(STATE);
    let last = read_state(&old);
    // Removes the name, never what a link leads to.
    match std::fs::remove_file(&old) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        other => other?,
    }
    let new = state_dir.join(STATE);
    if read_state(&new).is_none()
        && last.as_deref() == Some(gio::File::for_path(folder).uri().as_str())
    {
        std::fs::create_dir_all(state_dir)?;
        replace(&new, &last.unwrap_or_default())?;
    }
    Ok(())
}

/// The state file's text, without following a link; `None` if missing.
fn read_state(path: &Path) -> Option<String> {
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
        .open(path)
        .ok()?;
    let mut text = String::new();
    Read::by_ref(&mut file)
        .take(4096)
        .read_to_string(&mut text)
        .ok()?;
    Some(text.trim().to_owned())
}

/// Replaces `path` in one step, through a new file in the same folder: an
/// existing file or link named like it is never written through. When
/// `path` is a link, as with dotfiles kept elsewhere, its target is
/// replaced instead, and keeps its permissions.
fn replace(path: &Path, text: &str) -> io::Result<()> {
    let target = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => path.canonicalize()?,
        _ => path.to_owned(),
    };
    let mode = std::fs::metadata(&target).map(|m| m.permissions().mode() & 0o777);
    let dir = target
        .parent()
        .map_or_else(|| PathBuf::from("/"), Path::to_owned);
    let mut new = tempfile::NamedTempFile::new_in(dir)?;
    new.write_all(text.as_bytes())?;
    if let Ok(mode) = mode {
        new.as_file()
            .set_permissions(std::fs::Permissions::from_mode(mode))?;
    }
    new.persist(&target).map_err(|e| e.error)?;
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
struct Change {
    /// The new bookmarks file, `None` if it stays as it is.
    text: Option<String>,
    /// The state to keep.
    state: String,
    /// The user removed TuxDrop's bookmark.
    removed: bool,
}

/// What to do with the bookmarks file `text`, when TuxDrop's own bookmark
/// is `last`, for `uri`, the folder in use, `wanted` or not.
fn edit(text: &str, last: Option<&str>, uri: &str, wanted: bool) -> Change {
    let uri_of = |line: &str| line.split(' ').next().unwrap_or("").to_owned();
    let has = |u: &str| text.lines().any(|l| uri_of(l) == u);
    let keep = |state: &str| Change {
        text: None,
        state: state.into(),
        removed: false,
    };
    // Every line but TuxDrop's, which `with` replaces.
    let rewrite = |old: &str, with: Option<&str>| {
        let mut lines = Vec::new();
        for line in text.lines() {
            if uri_of(line) != old {
                lines.push(line.to_owned());
            } else if let Some(with) = with {
                lines.push(line.replacen(old, with, 1));
            }
        }
        let mut new = lines.join("\n");
        if !new.is_empty() {
            new.push('\n');
        }
        new
    };
    match last {
        Some(old) if !has(old) => Change {
            text: None,
            state: NONE.into(),
            removed: wanted,
        },
        Some(old) if !wanted => Change {
            text: Some(rewrite(old, None)),
            state: NONE.into(),
            removed: false,
        },
        Some(old) if old == uri => keep(uri),
        // The folder changed: the line takes the new folder, in its place,
        // or goes if the user bookmarked the new folder already.
        Some(old) => {
            let already = has(uri);
            Change {
                text: Some(rewrite(old, (!already).then_some(uri))),
                state: if already { NONE } else { uri }.into(),
                removed: false,
            }
        }
        None if !wanted || has(uri) => keep(NONE),
        None => {
            let mut new = text.to_owned();
            if !new.is_empty() && !new.ends_with('\n') {
                new.push('\n');
            }
            new.push_str(uri);
            new.push('\n');
            Change {
                text: Some(new),
                state: uri.into(),
                removed: false,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "file:///home/me/TuxDrop";
    const B: &str = "file:///home/me/Pictures/AirDrop%20in";

    fn added(text: &str, state: &str) -> Change {
        Change {
            text: Some(text.into()),
            state: state.into(),
            removed: false,
        }
    }

    fn kept(state: &str) -> Change {
        Change {
            text: None,
            state: state.into(),
            removed: false,
        }
    }

    #[test]
    fn added_once_after_the_other_lines() {
        let text = "file:///home/me/Documents\nfile:///home/me/Music Songs";
        let change = edit(text, None, A, true);
        assert_eq!(
            change,
            added(
                "file:///home/me/Documents\nfile:///home/me/Music Songs\nfile:///home/me/TuxDrop\n",
                A
            )
        );
        assert_eq!(edit(&change.text.unwrap(), Some(A), A, true), kept(A));
        assert_eq!(
            edit("", None, A, true),
            added("file:///home/me/TuxDrop\n", A)
        );
    }

    #[test]
    fn a_bookmark_the_user_has_is_left_alone() {
        let text = "file:///home/me/TuxDrop Received\n";
        assert_eq!(edit(text, None, A, true), kept(NONE));
        // Another folder later: added, the user's line stays.
        assert_eq!(
            edit(text, None, B, true),
            added(&format!("file:///home/me/TuxDrop Received\n{B}\n"), B)
        );
        // Turned off: the user's line stays too.
        assert_eq!(edit(text, None, A, false), kept(NONE));
    }

    #[test]
    fn a_bookmark_the_user_removed_turns_the_setting_off() {
        let text = "file:///home/me/Documents\n";
        let change = edit(text, Some(A), A, true);
        assert_eq!(change.text, None);
        assert_eq!(change.state, NONE);
        assert!(change.removed);
        // Off, nothing is added; on again, it comes back.
        assert_eq!(edit(text, None, A, false), kept(NONE));
        assert_eq!(edit(text, None, A, true).text, Some(format!("{text}{A}\n")));
    }

    #[test]
    fn turned_off_removes_only_its_own_line() {
        let text = format!("file:///home/me/Documents\n{A}\n");
        assert_eq!(
            edit(&text, Some(A), A, false),
            added("file:///home/me/Documents\n", NONE)
        );
        assert_eq!(edit(&format!("{A}\n"), Some(A), A, false), added("", NONE));
    }

    #[test]
    fn the_bookmark_follows_the_folder_in_its_place() {
        let text =
            "file:///home/me/Documents\nfile:///home/me/TuxDrop Received\nfile:///home/me/Music\n";
        assert_eq!(
            edit(text, Some(A), B, true),
            added(
                "file:///home/me/Documents\nfile:///home/me/Pictures/AirDrop%20in Received\nfile:///home/me/Music\n",
                B
            )
        );
        // Already bookmarked by the user: the old line goes.
        let both = format!("{A}\n{B}\n");
        assert_eq!(
            edit(&both, Some(A), B, true),
            added(&format!("{B}\n"), NONE)
        );
    }

    #[test]
    fn written_in_place_of_a_link_never_through_it() {
        let dir = tempfile::tempdir().unwrap();
        let victim = dir.path().join("victim");
        std::fs::write(&victim, "keep").unwrap();
        // A link named like the temporary file of before.
        std::os::unix::fs::symlink(&victim, dir.path().join("bookmark.tuxdrop-new")).unwrap();
        replace(&dir.path().join("bookmark"), A).unwrap();
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
        assert_eq!(read_state(&dir.path().join("bookmark")).as_deref(), Some(A));
        // A state file that is a link is not read.
        std::os::unix::fs::symlink(&victim, dir.path().join("linked")).unwrap();
        assert_eq!(read_state(&dir.path().join("linked")), None);
    }

    #[test]
    fn a_linked_bookmarks_file_keeps_its_link_and_mode() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("dotfiles-bookmarks");
        std::fs::write(&real, "old").unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = dir.path().join("bookmarks");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        replace(&link, "new").unwrap();
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "new");
        assert_eq!(
            std::fs::metadata(&real).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn the_old_state_is_taken_over_only_for_the_folder() {
        let old = tempfile::tempdir().unwrap();
        let new = tempfile::tempdir().unwrap();
        let folder = Path::new("/home/me/TuxDrop");
        let uri = gio::File::for_path(folder).uri().to_string();
        std::fs::write(old.path().join(STATE), "file:///home/me/Documents\n").unwrap();
        take_over(folder, new.path(), old.path()).unwrap();
        assert!(!old.path().join(STATE).exists());
        assert_eq!(read_state(&new.path().join(STATE)), None);
        std::fs::write(old.path().join(STATE), format!("{uri}\n")).unwrap();
        take_over(folder, new.path(), old.path()).unwrap();
        assert_eq!(read_state(&new.path().join(STATE)), Some(uri));
    }
}
