//! A client of the session daemon, for the programs that send files.

use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use rustix::fs::OFlags;
use zbus::proxy;
use zbus::zvariant::Fd;

use crate::i18n::{gettext, n_};

// The names have to be literals here. A test checks them against the
// identifiers after a rename.
/// The session daemon's API, as documented in `docs/dbus-api.md`. Only
/// what the command line and the receiver picker need is here.
#[proxy(
    interface = "io.github.antonin_biernacki.TuxDrop.Daemon1",
    default_service = "io.github.antonin_biernacki.TuxDrop",
    default_path = "/io/github/antonin_biernacki/TuxDrop"
)]
pub trait Daemon {
    /// Becomes visible for `seconds`, 0 meaning until `Stop`. When already
    /// visible, only the end changes.
    fn set_visible(&self, seconds: u32) -> zbus::Result<()>;

    /// Stops being visible.
    fn stop(&self) -> zbus::Result<()>;

    /// Looks for nearby receivers for `seconds`, 0 meaning to stop.
    fn browse(&self, seconds: u32) -> zbus::Result<()>;

    /// The receivers found by the running or the last browse: id, name,
    /// model. To call after `Browse`, since a browse that already runs
    /// sends no `PeerFound` again for them.
    fn peers(&self) -> zbus::Result<Vec<(String, String, String)>>;

    /// Sends `files`, each a name and a file opened for reading (see
    /// `open_files`), to `receiver`, an id from `PeerFound`. Returns the
    /// transfer's id.
    fn send(&self, files: &[(&str, Fd<'_>)], receiver: &str) -> zbus::Result<u64>;

    /// Whether a transfer to `receiver` is slow, unless `may_leave_wifi` lets
    /// it leave the Wi-Fi network in use.
    fn needs_wifi_left(&self, receiver: &str) -> zbus::Result<bool>;

    /// Lets the next `send` leave the Wi-Fi network until it ends.
    fn may_leave_wifi(&self) -> zbus::Result<()>;

    /// Cancels transfer `id`, which ends with `SendFailed`.
    fn cancel(&self, id: u64) -> zbus::Result<()>;

    /// Sends web links to `receiver`, as `send` does files.
    fn send_urls(&self, urls: &[&str], receiver: &str) -> zbus::Result<u64>;

    /// A receiver answered while browsing. `name` and `model` are its own.
    #[zbus(signal)]
    fn peer_found(&self, id: &str, name: &str, model: &str) -> zbus::Result<()>;

    /// The receiver `id` went away, or a new browse started.
    #[zbus(signal)]
    fn peer_lost(&self, id: &str) -> zbus::Result<()>;

    /// The receiver accepted transfer `id`: the upload starts.
    #[zbus(signal)]
    fn send_accepted(&self, id: u64) -> zbus::Result<()>;

    /// Transfer `id` uploaded `sent` bytes out of `total`.
    #[zbus(signal)]
    fn send_progress(&self, id: u64, sent: u64, total: u64) -> zbus::Result<()>;

    /// The receiver declined transfer `id`, or did not answer in time.
    #[zbus(signal)]
    fn send_declined(&self, id: u64) -> zbus::Result<()>;

    /// Transfer `id` reached the receiver.
    #[zbus(signal)]
    fn send_done(&self, id: u64) -> zbus::Result<()>;

    /// Transfer `id` failed or was cancelled.
    #[zbus(signal)]
    fn send_failed(&self, id: u64, reason: &str) -> zbus::Result<()>;

    /// Whether the radio can be used, as a word: `ready`, `no-card`...
    #[zbus(property)]
    fn compatibility(&self) -> zbus::Result<String>;

    /// Whether becoming visible turns off the Wi-Fi connection that is up.
    #[zbus(property)]
    fn turns_wifi_off(&self) -> zbus::Result<bool>;

    /// Where Bluetooth stands: `ready`, `off`, `blocked` or `missing`.
    #[zbus(property)]
    fn bluetooth(&self) -> zbus::Result<String>;

    /// `off`, `starting`, `visible` or `stopping` (giving the radio back).
    #[zbus(property)]
    fn state(&self) -> zbus::Result<String>;

    /// Whether browsing is starting or running.
    #[zbus(property)]
    fn browsing(&self) -> zbus::Result<bool>;

    /// Whether the daemon holds the radio: visible, browsing or sending.
    #[zbus(property)]
    fn busy(&self) -> zbus::Result<bool>;

    /// When visibility ends, in seconds since the Unix epoch. 0 when off,
    /// or when visible until `Stop`.
    #[zbus(property)]
    fn visible_until(&self) -> zbus::Result<u64>;

    /// False when requests are accepted without asking while visible for
    /// 10 minutes or less.
    #[zbus(property)]
    fn ask_before_receiving(&self) -> zbus::Result<bool>;

    /// Whether requests are accepted without asking now.
    #[zbus(property)]
    fn accepts_without_asking(&self) -> zbus::Result<bool>;
}

/// What the id and the model of a Quick Share device start with. The model
/// goes on with its kind: `phone`, `tablet`, `computer`, or nothing.
pub const QUICK_SHARE: &str = "quickshare:";

/// The kind of device a receiver is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Phone,
    Tablet,
    Computer,
    Other,
}

impl Kind {
    /// From the model a receiver announces, such as `iPhone13,2`, else from
    /// its name: an iPhone doesn't give its model.
    pub fn new(model: &str, name: &str) -> Kind {
        match Kind::from_model(model) {
            Kind::Other => Kind::from_name(name),
            kind => kind,
        }
    }

    /// From the name, whatever the case: devices are called "iPhone" or
    /// "Lea's MacBook Air" by default.
    fn from_name(name: &str) -> Kind {
        let name = name.to_lowercase();
        // "mac" is in other words, such as first names: only on its own.
        let word = |word: &str| {
            name.match_indices(word).any(|(at, _)| {
                !name[..at].ends_with(char::is_alphabetic)
                    && !name[at + word.len()..].starts_with(char::is_alphabetic)
            })
        };
        if name.contains("iphone") {
            Kind::Phone
        } else if name.contains("ipad") {
            Kind::Tablet
        } else if name.contains("macbook") || word("imac") || word("mac") {
            Kind::Computer
        } else {
            Kind::Other
        }
    }

    fn from_model(model: &str) -> Kind {
        if let Some(kind) = model.strip_prefix(QUICK_SHARE) {
            return match kind {
                "phone" => Kind::Phone,
                "tablet" => Kind::Tablet,
                "computer" => Kind::Computer,
                _ => Kind::Other,
            };
        }
        if model.starts_with("iPhone") {
            Kind::Phone
        } else if model.starts_with("iPad") {
            Kind::Tablet
        } else if model.starts_with("Mac") || model.starts_with("iMac") {
            Kind::Computer
        } else {
            Kind::Other
        }
    }

    /// How a device of this model is called, `None` when unknown.
    pub fn label(self, model: &str) -> Option<&'static str> {
        if model.starts_with(QUICK_SHARE) {
            return Some("Quick Share");
        }
        match self {
            Kind::Phone => Some("iPhone"),
            Kind::Tablet => Some("iPad"),
            Kind::Computer => Some("Mac"),
            Kind::Other => None,
        }
    }
}

/// What a device needs to answer, to say after none did. In English:
/// translate it where it shows.
pub const CHECK_DEVICE: &str = n_(
    "Check that the device is unlocked, with its screen on, and that AirDrop is set to Everyone for 10 Minutes, or Quick Share to Everyone.",
);

/// `text` from another device, safe to show: control characters, which
/// could drive a terminal, and invisible format characters, which could
/// change how it shows (`rapport<U+202E>fdp.exe`), are dropped, and so
/// are spaces around it.
pub fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !crate::text::is_format(*c))
        .collect::<String>()
        .trim()
        .to_owned()
}

/// The message of a D-Bus error, without its name when the daemon gave a
/// message. It may quote another device, so it is cleaned like its text.
pub fn error_message(e: &zbus::Error) -> String {
    let message = match e {
        zbus::Error::MethodError(_, Some(message), _) => message.clone(),
        zbus::Error::MethodError(name, None, _) => name.to_string(),
        e => e.to_string(),
    };
    clean(&message)
}

/// Whether `e` says the daemon isn't running and can't be started.
pub fn not_running(e: &zbus::Error) -> bool {
    matches!(
        e,
        zbus::Error::MethodError(name, _, _)
            if name.as_str() == "org.freedesktop.DBus.Error.ServiceUnknown"
                || name.as_str() == "org.freedesktop.DBus.Error.NameHasNoOwner"
                || name.as_str() == "org.freedesktop.DBus.Error.Spawn.ChildExited"
    )
}

/// The most files one `Send` takes: each goes as a descriptor, and the
/// kernel passes at most 253 in a message (`SCM_MAX_FD`).
pub const MAX_FILES: usize = 253;

/// The files to send, opened here: the daemon can't open them itself, its
/// sandbox hides the home folder. Each comes with the name the receiver
/// sees. Folders are refused: a folder's descriptor would let the daemon
/// reach its parents.
pub fn open_files(paths: &[impl AsRef<Path>]) -> Result<Vec<(String, File)>, String> {
    if paths.len() > MAX_FILES {
        return Err(too_many(paths.len()));
    }
    paths
        .iter()
        .map(|path| {
            let path = path.as_ref();
            let name = path.file_name().and_then(|n| n.to_str()).ok_or_else(|| {
                gettext("{file} has a name that can't be sent.")
                    .replace("{file}", &path.display().to_string())
            })?;
            let failed = |e: std::io::Error| format!("{}: {e}", path.display());
            // Checked before opening too, so that a device is never opened.
            let before = std::fs::metadata(path).map_err(failed)?;
            check_kind(&before, name)?;
            // Without blocking: a named pipe put in its place meanwhile
            // would otherwise wait for a writer, forever. Nor does a
            // terminal become the program's.
            let file = std::fs::OpenOptions::new()
                .read(true)
                .custom_flags((OFlags::NONBLOCK | OFlags::NOCTTY).bits() as i32)
                .open(path)
                .map_err(failed)?;
            let meta = file.metadata().map_err(failed)?;
            check_kind(&meta, name)?;
            // A regular file: reads block again, as the daemon expects.
            let flags = rustix::fs::fcntl_getfl(&file).map_err(|e| failed(e.into()))?;
            rustix::fs::fcntl_setfl(&file, flags - OFlags::NONBLOCK)
                .map_err(|e| failed(e.into()))?;
            Ok((name.to_owned(), file))
        })
        .collect()
}

/// Says that `count` files are more than one sending takes.
pub fn too_many(count: usize) -> String {
    gettext("{count} files are too many to send at once. Send at most {max} at a time.")
        .replace("{count}", &count.to_string())
        .replace("{max}", &MAX_FILES.to_string())
}

/// Only regular files can be sent.
fn check_kind(meta: &std::fs::Metadata, name: &str) -> Result<(), String> {
    if meta.is_dir() {
        return Err(gettext(
            "{name} is a folder. Folders can't be sent yet. Send the files in it.",
        )
        .replace("{name}", name));
    }
    if !meta.is_file() {
        return Err(gettext("{name} is not a file.").replace("{name}", name));
    }
    Ok(())
}

/// `open_files` as `Send` takes them.
pub fn send_args(files: &[(String, File)]) -> Vec<(&str, Fd<'_>)> {
    files
        .iter()
        .map(|(name, file)| (name.as_str(), Fd::from(file.as_fd())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DBUS_INTERFACE, DBUS_NAME, OBJECT_PATH};

    #[test]
    fn proxy_names_match_identifiers() {
        let source = include_str!("client.rs");
        assert!(source.contains(&format!("interface = \"{DBUS_INTERFACE}\"")));
        assert!(source.contains(&format!("default_service = \"{DBUS_NAME}\"")));
        assert!(source.contains(&format!("default_path = \"{OBJECT_PATH}\"")));
    }

    #[test]
    fn control_characters_are_dropped() {
        assert_eq!(clean("My\x1b[2J iPhone\n"), "My[2J iPhone");
        assert_eq!(clean("rapport\u{202E}fdp.exe"), "rapportfdp.exe");
        assert_eq!(clean("a\u{200B}b\u{2028}c"), "abc");
    }

    #[test]
    fn kinds_from_models() {
        assert_eq!(Kind::from_model("iPhone13,2"), Kind::Phone);
        assert_eq!(Kind::from_model("iPad8,1"), Kind::Tablet);
        assert_eq!(Kind::from_model("MacBookPro18,3"), Kind::Computer);
        assert_eq!(Kind::from_model("Mac14,2"), Kind::Computer);
        assert_eq!(Kind::from_model("iMac21,1"), Kind::Computer);
        assert_eq!(Kind::from_model(""), Kind::Other);
        assert_eq!(Kind::from_model("Watch6,1"), Kind::Other);
        assert_eq!(Kind::from_model("quickshare:phone"), Kind::Phone);
        assert_eq!(Kind::from_model("quickshare:"), Kind::Other);
        // Not an iPhone.
        let label = |model| Kind::new(model, "").label(model);
        assert_eq!(label("quickshare:phone"), Some("Quick Share"));
        assert_eq!(label("iPhone13,2"), Some("iPhone"));
    }

    #[test]
    fn kinds_from_names_without_a_model() {
        for (name, kind) in [
            ("iPhone A12", Kind::Phone),
            ("IPHONE", Kind::Phone),
            ("iphoneA12", Kind::Phone),
            ("Mac's iPhone", Kind::Phone),
            ("iPad A9", Kind::Tablet),
            ("my-ipad2", Kind::Tablet),
            ("MacBook Air de L\u{e9}a", Kind::Computer),
            ("LeasMacbook", Kind::Computer),
            ("iMac", Kind::Computer),
            ("mac-mini", Kind::Computer),
            ("Mac de L\u{e9}a", Kind::Computer),
            ("MAC2", Kind::Computer),
            ("Macha", Kind::Other),
            ("Mac\u{e9}o", Kind::Other),
            ("Grimace", Kind::Other),
            ("L\u{e9}a", Kind::Other),
            ("", Kind::Other),
        ] {
            assert_eq!(Kind::new("", name), kind, "{name:?}");
        }
        // The model comes first.
        assert_eq!(Kind::new("iPad8,1", "Not an iPhone"), Kind::Tablet);
    }

    #[test]
    fn files_are_opened_and_folders_refused() {
        let dir = std::env::temp_dir().join(format!("tuxdrop-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("photo.jpg");
        std::fs::write(&file, b"x").unwrap();
        let opened = open_files(&[&file]).unwrap();
        assert_eq!(opened[0].0, "photo.jpg");
        assert_eq!(send_args(&opened)[0].0, "photo.jpg");
        // Opened without blocking, then reads block again.
        let flags = rustix::fs::fcntl_getfl(&opened[0].1).unwrap();
        assert!(!flags.contains(OFlags::NONBLOCK));
        let e = open_files(&[&dir]).unwrap_err();
        assert!(e.contains("Folders can't be sent yet"), "{e}");
        assert!(open_files(&[dir.join("missing")]).is_err());
        assert!(open_files(&[Path::new("/dev/null")]).is_err());
        let many = vec![file.clone(); MAX_FILES + 1];
        assert!(open_files(&many).unwrap_err().contains("too many"));
        // A named pipe without a writer is refused, not waited for.
        let pipe = dir.join("pipe");
        if std::process::Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .is_ok_and(|s| s.success())
        {
            let e = open_files(&[&pipe]).unwrap_err();
            assert!(e.contains("is not a file"), "{e}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
