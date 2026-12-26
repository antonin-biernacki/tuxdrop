//! The user's settings, from GSettings (schema `APP_ID`).
//!
//! Any program in the session can write them, so every value is checked
//! here: a bad one is logged and the default is used instead. The daemon
//! only reads them: its D-Bus filter lets dconf's change signals through,
//! not its writes.

use std::sync::{Arc, OnceLock, RwLock};

use gio::prelude::*;
use tokio::sync::watch;
use tuxdrop_common::APP_ID;

/// The name nearby devices show, at most one mDNS label.
const NAME_MAX_BYTES: usize = 63;

/// The settings the daemon uses, as checked.
pub struct Settings {
    /// `None`: the device's name.
    name: RwLock<Option<String>>,
    /// The receive folder as set, checked by `tuxdrop-daemon --prepare`
    /// before the daemon starts.
    folder: watch::Sender<String>,
    /// Whether to ask before accepting a request.
    ask: watch::Sender<bool>,
    /// Whether AirDrop, and Quick Share, are used.
    airdrop: watch::Sender<bool>,
    quick_share: watch::Sender<bool>,
}

static SETTINGS: OnceLock<Arc<Settings>> = OnceLock::new();

impl Settings {
    /// Reads the settings, then follows their changes on a thread of its
    /// own, which runs GLib's main loop for GSettings' signals. Without the
    /// schema, as when the daemon runs from the build tree, the defaults
    /// stay.
    pub fn start() -> Arc<Self> {
        SETTINGS
            .get_or_init(|| {
                let settings = Arc::new(Settings {
                    name: RwLock::new(None),
                    folder: watch::Sender::new(String::new()),
                    ask: watch::Sender::new(true),
                    airdrop: watch::Sender::new(true),
                    quick_share: watch::Sender::new(true),
                });
                let (ready, wait) = std::sync::mpsc::channel();
                let watched = settings.clone();
                let spawned = std::thread::Builder::new()
                    .name("settings".into())
                    .spawn(move || watched.follow(ready));
                if spawned.is_ok() {
                    let _ = wait.recv();
                }
                settings
            })
            .clone()
    }

    fn follow(self: Arc<Self>, ready: std::sync::mpsc::Sender<()>) {
        let context = gio::glib::MainContext::new();
        let _ = context.with_thread_default(|| {
            let Some(gsettings) = open() else {
                tracing::warn!("the GSettings schema {APP_ID} is not installed: using defaults");
                let _ = ready.send(());
                return;
            };
            self.read(&gsettings, None);
            let me = self.clone();
            gsettings.connect_changed(None, move |gsettings, key| me.read(gsettings, Some(key)));
            let _ = ready.send(());
            gio::glib::MainLoop::new(Some(&context), false).run();
        });
    }

    /// Reads `key`, or every key the daemon uses.
    fn read(&self, gsettings: &gio::Settings, key: Option<&str>) {
        if key.is_none_or(|k| k == "display-name") {
            let raw = gsettings.string("display-name");
            let name = check_name(&raw).unwrap_or_else(|e| {
                let raw = tuxdrop_common::text::shorten(&raw, 80);
                tracing::warn!("display-name {raw:?} {e}: using the device's name");
                None
            });
            *self.name.write().unwrap() = name;
        }
        if key.is_none_or(|k| k == "receive-folder") {
            self.folder
                .send_replace(gsettings.string("receive-folder").into());
        }
        for (name, set) in [
            ("airdrop", &self.airdrop),
            ("quick-share", &self.quick_share),
        ] {
            if key.is_none_or(|k| k == name) {
                let on = gsettings.boolean(name);
                if set.send_replace(on) != on {
                    tracing::info!("{name}: {on}");
                }
            }
        }
        if key.is_none_or(|k| k == "ask-before-receiving") {
            let ask = gsettings.boolean("ask-before-receiving");
            if self.ask.send_replace(ask) != ask {
                tracing::info!("ask-before-receiving: {ask}");
            }
        }
    }

    /// The receive folder as set now: changes once the user picks another.
    pub fn folder(&self) -> watch::Receiver<String> {
        self.folder.subscribe()
    }

    /// Whether to ask before accepting a request, as set now.
    pub fn ask(&self) -> watch::Receiver<bool> {
        self.ask.subscribe()
    }

    /// Whether AirDrop is used, as set now.
    pub fn airdrop(&self) -> watch::Receiver<bool> {
        self.airdrop.subscribe()
    }

    /// Whether Quick Share is used, as set now.
    pub fn quick_share(&self) -> watch::Receiver<bool> {
        self.quick_share.subscribe()
    }
}

/// Whether AirDrop is used.
pub fn airdrop() -> bool {
    SETTINGS.get().is_none_or(|s| *s.airdrop.borrow())
}

/// Whether Quick Share is used, when it is installed.
pub fn quick_share() -> bool {
    SETTINGS.get().is_none_or(|s| *s.quick_share.borrow())
}

/// Whether to ask before accepting a request. True until the settings are
/// read, and without them.
pub fn asks_before_receiving() -> bool {
    SETTINGS.get().is_none_or(|s| *s.ask.borrow())
}

/// The settings, for a program that only reads them once, as
/// `tuxdrop-daemon --prepare` does.
pub fn open() -> Option<gio::Settings> {
    let source = gio::SettingsSchemaSource::default()?;
    source.lookup(APP_ID, true)?;
    Some(gio::Settings::new(APP_ID))
}

/// The name nearby devices show: the one set, else GNOME's device name.
pub async fn display_name() -> String {
    let set = SETTINGS.get().and_then(|s| s.name.read().unwrap().clone());
    match set {
        Some(name) => name,
        None => crate::receive::computer_name().await,
    }
}

/// Checks a display name. `None`: empty, so the device's name.
fn check_name(raw: &str) -> Result<Option<String>, String> {
    let name = raw.trim();
    if name.is_empty() {
        return Ok(None);
    }
    if name.chars().any(char::is_control) {
        return Err("has control characters".into());
    }
    if name.chars().any(tuxdrop_common::text::is_format) {
        return Err("has invisible format characters".into());
    }
    if name.len() > NAME_MAX_BYTES {
        return Err(format!("is longer than {NAME_MAX_BYTES} bytes"));
    }
    Ok(Some(name.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_trimmed_and_checked() {
        assert_eq!(check_name("  "), Ok(None));
        assert_eq!(check_name(" Anto's PC "), Ok(Some("Anto's PC".into())));
        assert!(check_name("two\nlines").is_err());
        assert!(check_name("tab\there").is_err());
        assert!(check_name("\u{1b}[31mred").is_err());
        assert!(check_name("PC\u{202E}evil").is_err());
        assert!(check_name("PC\u{2028}two").is_err());
        assert_eq!(check_name(&"a".repeat(63)), Ok(Some("a".repeat(63))));
        assert!(check_name(&"a".repeat(64)).is_err());
        // 2 bytes each in UTF-8.
        assert!(check_name(&"\u{e9}".repeat(31)).is_ok());
        assert!(check_name(&"\u{e9}".repeat(32)).is_err());
    }
}
