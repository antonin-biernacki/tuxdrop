//! What to tell the user when the radio can't be used, by the daemon's
//! `Compatibility`. The wording is the same as in the Quick Settings menu
//! (`shell-extension/compat.js`): keep both in step.

/// The `Compatibility` word when the radio can be used.
pub const READY: &str = "ready";

/// Stands for the daemon itself not running, which has no
/// `Compatibility`.
pub const NOT_RUNNING: &str = "not-running";

/// The Wi-Fi cards and adapters owly is known to work with.
pub const COMPATIBLE_ADAPTERS: &str = "https://github.com/t4t5/owly#supported-hardware";

const TROUBLESHOOTING: &str = concat!(
    env!("CARGO_PKG_REPOSITORY"),
    "/blob/main/docs/troubleshooting.md"
);

use crate::i18n::{gettext, n_};

/// Why the radio can't be used, and where to read more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocker {
    /// In English: `Blocker::message` translates it.
    pub reason: &'static str,
    /// A page that helps: a section of `docs/troubleshooting.md`, or the
    /// list of compatible adapters.
    pub help: Option<String>,
}

impl Blocker {
    /// The reason, translated.
    pub fn message(&self) -> String {
        gettext(self.reason)
    }
}

/// What blocks the radio for `state`, a `Compatibility` word or
/// `NOT_RUNNING`. `None` when ready, or for a word this version doesn't
/// know.
pub fn blocker(state: &str) -> Option<Blocker> {
    let section = |s: &str| Some(format!("{TROUBLESHOOTING}#{s}"));
    let adapters = || Some(COMPATIBLE_ADAPTERS.to_owned());
    let (reason, help) = match state {
        NOT_RUNNING => (
            n_("The TuxDrop service isn't running. Try reinstalling TuxDrop."),
            section("the-service-isnt-running"),
        ),
        "unavailable" => (
            n_("A component TuxDrop needs is missing. Try reinstalling TuxDrop."),
            section("a-component-is-missing"),
        ),
        "no-card" => (
            n_("No Wi-Fi card found. TuxDrop needs a compatible one."),
            adapters(),
        ),
        "card-unplugged" => (
            n_("The Wi-Fi card set up for TuxDrop isn't plugged in."),
            None,
        ),
        "card-unsupported" => (
            n_("This Wi-Fi card doesn't work with TuxDrop yet."),
            adapters(),
        ),
        "wifi-disconnected" => (n_("Connect to a Wi-Fi network to use TuxDrop."), None),
        "wrong-network" => (
            n_(
                "TuxDrop can't work on this Wi-Fi network. Try another network, or use a compatible USB Wi-Fi adapter.",
            ),
            section("not-on-this-network"),
        ),
        "needs-setup" => (
            n_("TuxDrop needs a little setup on this computer."),
            section("needs-setup"),
        ),
        "turned-off" => (
            n_(
                "AirDrop is turned off, and Quick Share is turned off or not installed. Turn one on in TuxDrop's settings.",
            ),
            section("quick-share"),
        ),
        _ => return None,
    };
    Some(Blocker { reason, help })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_has_no_blocker() {
        assert_eq!(blocker(READY), None);
        assert_eq!(blocker("something-new"), None);
    }

    #[test]
    fn every_state_of_the_extension_has_the_same_reason() {
        let extension = include_str!("../../shell-extension/compat.js");
        for state in [
            NOT_RUNNING,
            "unavailable",
            "no-card",
            "card-unplugged",
            "card-unsupported",
            "wifi-disconnected",
            "wrong-network",
            "needs-setup",
            "turned-off",
        ] {
            let b = blocker(state).unwrap();
            assert!(extension.contains(&format!("'{state}'")), "{state}");
            // The extension quotes with ' or ", and escapes nothing else.
            let quoted = [format!("'{}'", b.reason), format!("\"{}\"", b.reason)];
            assert!(
                quoted.iter().any(|q| extension.contains(q.as_str())),
                "{state}: {}",
                b.reason
            );
        }
    }

    /// The anchors GitHub gives the sections of docs/troubleshooting.md.
    fn troubleshooting_sections() -> Vec<String> {
        include_str!("../../docs/troubleshooting.md")
            .lines()
            .filter_map(|l| l.strip_prefix("## "))
            .map(|h| h.to_lowercase().replace(' ', "-").replace('\'', ""))
            .collect()
    }

    #[test]
    fn help_points_to_troubleshooting_sections() {
        let sections = troubleshooting_sections();
        for state in [
            NOT_RUNNING,
            "unavailable",
            "no-card",
            "card-unplugged",
            "card-unsupported",
            "wifi-disconnected",
            "wrong-network",
            "needs-setup",
            "turned-off",
        ] {
            let Some(help) = blocker(state).unwrap().help else {
                continue;
            };
            if help == COMPATIBLE_ADAPTERS {
                continue;
            }
            let anchor = help
                .strip_prefix(&format!("{TROUBLESHOOTING}#"))
                .unwrap_or_else(|| panic!("{state}: {help} is not in troubleshooting.md"));
            assert!(
                sections.iter().any(|s| s == anchor),
                "no section for #{anchor}"
            );
        }
    }

    #[test]
    fn the_extension_points_to_troubleshooting_sections() {
        let sections = troubleshooting_sections();
        let extension = include_str!("../../shell-extension/compat.js");
        let anchors: Vec<&str> = extension
            .lines()
            .filter_map(|l| l.trim().strip_prefix("help: '"))
            .filter_map(|l| l.strip_suffix("',"))
            .collect();
        assert_eq!(anchors.len(), 5, "the extension's help lines changed form");
        for anchor in anchors {
            assert!(
                sections.iter().any(|s| s == anchor),
                "no section for #{anchor}"
            );
        }
    }
}
