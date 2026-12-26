//! Counts the transfers under way, both ways, for the `Transferring`
//! property: the extension animates its icon meanwhile. Also says why one
//! failed.

use std::sync::Arc;

use tokio::sync::watch;
use tuxdrop_common::i18n::gettext;

/// How many transfers run.
#[derive(Debug, Default)]
pub struct Transfers {
    running: watch::Sender<usize>,
}

/// A transfer under way, until dropped.
#[derive(Debug)]
pub struct UnderWay(Arc<Transfers>);

impl Transfers {
    pub fn begin(self: &Arc<Self>) -> UnderWay {
        self.running.send_modify(|n| *n += 1);
        UnderWay(self.clone())
    }

    pub fn any(&self) -> bool {
        *self.running.borrow() > 0
    }

    /// Follows how many run.
    pub fn watch(&self) -> watch::Receiver<usize> {
        self.running.subscribe()
    }
}

impl Drop for UnderWay {
    fn drop(&mut self) {
        self.0.running.send_modify(|n| *n -= 1);
    }
}

/// What owly says, in parts, when the other device closes the connection or
/// goes silent during a transfer. The system's own errors go by their number,
/// since their text is in the user's language: broken pipe, connection
/// aborted, reset and timed out.
const INTERRUPTED: [&str; 11] = [
    "connection closed before a response",
    "peer closed connection",
    "stopped reading",
    "timed out",
    "(os error 32)",
    "(os error 103)",
    "(os error 104)",
    "(os error 110)",
    // What rquickshare's service says.
    "connection was closed",
    "Cancelled by the",
    "early eof",
];

/// Why a transfer failed, to show, from what owly says: English, for
/// developers. The rest, such as a full disk, is left as it is.
pub fn explain(reason: &str) -> String {
    if INTERRUPTED.iter().any(|part| reason.contains(part)) {
        gettext(
            "The transfer was interrupted. It was cancelled on the other device, or the connection was lost.",
        )
    } else if reason.starts_with("upload refused") {
        gettext("The other device refused the files.")
    } else {
        reason.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use owly_airdrop::proto::sender::ResponseError;

    #[test]
    fn interruptions_are_explained() {
        // owly's own text, in case it changes.
        let closed = ResponseError::Closed.to_string();
        let silent = "peer closed connection without sending TLS close_notify: https://docs.rs/";
        let reset = std::io::Error::from_raw_os_error(104).to_string();
        for reason in [closed.as_str(), silent, "timed out", &reset] {
            let shown = explain(reason);
            assert!(
                shown.starts_with("The transfer was interrupted"),
                "{reason}"
            );
        }
        assert_eq!(
            explain("upload refused with 500"),
            "The other device refused the files."
        );
        assert_eq!(
            explain("No space left on device"),
            "No space left on device"
        );
    }

    #[test]
    fn until_the_last_one_ends() {
        let transfers = Arc::<Transfers>::default();
        assert!(!transfers.any());
        let first = transfers.begin();
        let second = transfers.begin();
        drop(first);
        assert!(transfers.any());
        drop(second);
        assert!(!transfers.any());
    }
}
