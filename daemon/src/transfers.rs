//! Counts the transfers under way, both ways, for the `Transferring`
//! property: the extension animates its icon meanwhile.

use std::sync::Arc;

use tokio::sync::watch;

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

#[cfg(test)]
mod tests {
    use super::*;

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
