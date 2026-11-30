//! The receive folder's bookmark in the sidebar of Files (Nautilus): a line
//! of GTK's bookmarks file, `~/.config/gtk-3.0/bookmarks`.
//!
//! Written outside the daemon's sandbox: by `tuxdrop-daemon --prepare`
//! before each start, and by `tuxdrop-daemon --bookmark`, which the
//! settings window runs when `sidebar-bookmark` changes. The state
//! directory keeps the bookmark TuxDrop added, so that it follows the folder
//! and only that line is ever changed. A bookmark the user removed turns
//! `sidebar-bookmark` off. The other lines are left as they are.

use std::io;
use std::path::Path;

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
/// removes it. Failures are only logged: the bookmark is a convenience.
pub fn update(folder: &Path, state_dir: &Path) {
    let settings = crate::settings::open();
    let wanted = settings.as_ref().is_none_or(|s| s.boolean(KEY));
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
    let last = std::fs::read_to_string(&state_file).ok();
    let last = last
        .as_deref()
        .map(str::trim)
        .filter(|l| l.starts_with("file://"));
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

fn replace(path: &Path, text: &str) -> io::Result<()> {
    let new = path.with_extension("tuxdrop-new");
    std::fs::write(&new, text)?;
    std::fs::rename(new, path)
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
}
