//! Turns the GNOME Shell extension on at the first login after TuxDrop is
//! installed, so that installing it needs no more than logging out and in.
//!
//! Run as `tuxdrop-daemon --enable-extension` by the autostart file
//! `<APP_ID>.Enable.desktop`, outside the daemon's sandbox. GNOME Shell
//! looks for extensions when it starts: once it has found TuxDrop's, adding
//! it to `enabled-extensions` loads it at once.
//!
//! It does so once per user. A file in the state directory remembers it,
//! so an extension the user turns off later stays off, and one the user
//! turned off before (in `disabled-extensions`) is left off too.

use std::path::Path;

use gio::prelude::*;
use tuxdrop_common::EXTENSION_UUID;

const SCHEMA: &str = "org.gnome.shell";
const ENABLED: &str = "enabled-extensions";
const DISABLED: &str = "disabled-extensions";

/// In the state directory: there once the extension was turned on, or
/// found on or off already.
const DONE: &str = "extension-enabled";

pub fn enable_once(state_dir: &Path) -> Result<(), String> {
    let done = state_dir.join(DONE);
    if done.exists() {
        return Ok(());
    }
    let installed = gio::SettingsSchemaSource::default()
        .and_then(|source| source.lookup(SCHEMA, true))
        .is_some();
    if !installed {
        tracing::info!("GNOME Shell's settings are missing: nothing to turn on");
        return Ok(());
    }
    let settings = gio::Settings::new(SCHEMA);
    let enabled: Vec<String> = settings
        .strv(ENABLED)
        .iter()
        .map(|s| s.to_string())
        .collect();
    let disabled: Vec<String> = settings
        .strv(DISABLED)
        .iter()
        .map(|s| s.to_string())
        .collect();
    if let Some(enabled) = with_extension(&enabled, &disabled) {
        let enabled: Vec<&str> = enabled.iter().map(String::as_str).collect();
        settings
            .set_strv(ENABLED, enabled.as_slice())
            .map_err(|e| format!("cannot turn the extension on: {e}"))?;
        gio::Settings::sync();
        tracing::info!("turned the extension on");
    }
    std::fs::create_dir_all(state_dir)
        .and_then(|()| std::fs::write(&done, ""))
        .map_err(|e| format!("cannot write {}: {e}", done.display()))
}

/// The new `enabled-extensions`, or `None` when the user already turned the
/// extension on or off.
fn with_extension(enabled: &[String], disabled: &[String]) -> Option<Vec<String>> {
    let listed = |list: &[String]| list.iter().any(|uuid| uuid == EXTENSION_UUID);
    if listed(enabled) || listed(disabled) {
        return None;
    }
    let mut enabled = enabled.to_vec();
    enabled.push(EXTENSION_UUID.to_string());
    Some(enabled)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn adds_the_extension_after_the_others() {
        assert_eq!(
            with_extension(&list(&["a@b"]), &list(&["c@d"])),
            Some(list(&["a@b", EXTENSION_UUID]))
        );
    }

    #[test]
    fn leaves_an_extension_already_on() {
        assert_eq!(with_extension(&list(&[EXTENSION_UUID]), &[]), None);
    }

    #[test]
    fn leaves_an_extension_the_user_turned_off() {
        assert_eq!(with_extension(&[], &list(&[EXTENSION_UUID])), None);
    }
}
