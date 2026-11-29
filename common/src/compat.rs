//! What to tell the user when the radio can't be used, by the daemon's
//! `Compatibility`. The wording is the same as in the Quick Settings menu
//! (`shell-extension/visibility.js`): keep both in step.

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

/// Why the radio can't be used, and where to read more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocker {
    pub reason: &'static str,
    /// A page that helps: a section of `docs/troubleshooting.md`, or the
    /// list of compatible adapters.
    pub help: Option<String>,
}

/// What blocks the radio for `state`, a `Compatibility` word or
/// `NOT_RUNNING`. `None` when ready, or for a word this version doesn't
/// know.
pub fn blocker(state: &str) -> Option<Blocker> {
    let section = |s: &str| Some(format!("{TROUBLESHOOTING}#{s}"));
    let adapters = || Some(COMPATIBLE_ADAPTERS.to_owned());
    let (reason, help) = match state {
        NOT_RUNNING => (
            "The OwlyPost service isn't running. Try reinstalling OwlyPost.",
            section("the-service-isnt-running"),
        ),
        "unavailable" => (
            "A component OwlyPost needs is missing. Try reinstalling OwlyPost.",
            section("a-component-is-missing"),
        ),
        "no-card" => (
            "No Wi-Fi card found. OwlyPost needs a compatible one.",
            adapters(),
        ),
        "card-unplugged" => ("The Wi-Fi card set up for OwlyPost isn't plugged in.", None),
        "card-unsupported" => (
            "This Wi-Fi card doesn't work with OwlyPost yet.",
            adapters(),
        ),
        "wifi-disconnected" => ("Connect to a Wi-Fi network to use OwlyPost.", None),
        "wrong-network" => (
            "OwlyPost can't work on this Wi-Fi network. Try another network, or use a compatible USB Wi-Fi adapter.",
            section("not-on-this-network"),
        ),
        "needs-setup" => (
            "OwlyPost needs a little setup on this computer.",
            section("needs-setup"),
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
        let extension = include_str!("../../shell-extension/visibility.js");
        for state in [
            NOT_RUNNING,
            "unavailable",
            "no-card",
            "card-unplugged",
            "card-unsupported",
            "wifi-disconnected",
            "wrong-network",
            "needs-setup",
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

    #[test]
    fn help_points_to_troubleshooting_sections() {
        let doc = include_str!("../../docs/troubleshooting.md");
        let help = blocker("needs-setup").unwrap().help.unwrap();
        assert!(help.ends_with("docs/troubleshooting.md#needs-setup"));
        assert!(doc.contains("## Needs setup"));
    }
}
