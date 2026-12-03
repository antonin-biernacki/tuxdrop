//! Bluetooth before looking for devices and sending, as the send window and
//! the command check it: what to say when it can't be used. When it is only
//! off, the daemon turns it on without asking, since that cuts nothing.

use crate::compat::Blocker;
use crate::i18n::n_;

const TROUBLESHOOTING: &str = concat!(
    env!("CARGO_PKG_REPOSITORY"),
    "/blob/main/docs/troubleshooting.md"
);

/// What keeps Bluetooth from being used for `state`, the daemon's
/// `Bluetooth` word. `None` when it can be used, even if off, or for a word
/// this version doesn't know.
pub fn blocker(state: &str) -> Option<Blocker> {
    let (reason, section) = match state {
        "missing" => (
            n_("No Bluetooth found. TuxDrop needs it to look for devices and send."),
            "no-bluetooth",
        ),
        "stopped" => (
            n_(
                "The Bluetooth service isn't running. TuxDrop needs it to look for devices and send. Start it with: sudo systemctl enable --now bluetooth",
            ),
            "the-bluetooth-service-isnt-running",
        ),
        "blocked" => (
            n_(
                "Bluetooth is blocked by a switch or a key on this computer. Unblock it to look for devices and send.",
            ),
            "bluetooth-is-blocked",
        ),
        _ => return None,
    };
    Some(Blocker {
        reason,
        help: Some(format!("{TROUBLESHOOTING}#{section}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_missing_stopped_and_blocked_stop_browsing() {
        assert!(blocker("ready").is_none());
        assert!(blocker("off").is_none());
        assert!(blocker("something-new").is_none());
        assert!(blocker("missing").is_some());
        assert!(blocker("blocked").is_some());
        assert!(blocker("stopped").is_some());
    }

    #[test]
    fn the_help_sections_exist() {
        let doc = include_str!("../../docs/troubleshooting.md");
        for state in ["missing", "stopped", "blocked"] {
            let help = blocker(state).unwrap().help.unwrap();
            let anchor = help.split('#').nth(1).unwrap();
            let heading = doc
                .lines()
                .filter_map(|l| l.strip_prefix("## "))
                .map(|h| h.to_lowercase().replace(' ', "-").replace('\'', ""))
                .any(|h| h == anchor);
            assert!(heading, "no section for #{anchor}");
        }
    }
}
