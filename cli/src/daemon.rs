//! Reaching the session daemon, and what to say when it can't help.

use owlypost_common::client::{DaemonProxy, error_message, not_running};
use owlypost_common::compat::{self, Blocker};

use crate::Outcome;

/// The daemon. Reaching it starts it, through D-Bus activation.
pub async fn connect() -> Result<DaemonProxy<'static>, Outcome> {
    let connection = zbus::Connection::session()
        .await
        .map_err(|e| fail(Outcome::Failed, &e.to_string()))?;
    DaemonProxy::new(&connection)
        .await
        .map_err(|e| fail(Outcome::Failed, &e.to_string()))
}

/// What blocks the radio now, `None` when it can be used. Unknown words
/// count as usable: the daemon then says what is wrong when asked.
pub async fn blocker(daemon: &DaemonProxy<'_>) -> Result<Option<Blocker>, Outcome> {
    match daemon.compatibility().await {
        Ok(state) if state == compat::READY => Ok(None),
        Ok(state) => Ok(compat::blocker(&state)),
        Err(e) if not_running(&e) => Ok(compat::blocker(compat::NOT_RUNNING)),
        Err(e) => Err(failed(&e)),
    }
}

/// The daemon, once it is known to be able to use the radio.
pub async fn ready() -> Result<DaemonProxy<'static>, Outcome> {
    let daemon = connect().await?;
    match blocker(&daemon).await? {
        None => Ok(daemon),
        Some(blocker) => {
            eprintln!("owlypost: {}", describe(&blocker));
            Err(Outcome::Failed)
        }
    }
}

/// The reason, and where to read more on the next line.
pub fn describe(blocker: &Blocker) -> String {
    match &blocker.help {
        Some(help) => format!("{}\nSee {help}", blocker.reason),
        None => blocker.reason.to_owned(),
    }
}

/// Says that the daemon stopped, which ends any command that waits on it.
pub fn stopped() -> Outcome {
    fail(Outcome::Failed, "The OwlyPost service stopped.")
}

/// Says what the daemon answered.
pub fn failed(e: &zbus::Error) -> Outcome {
    if not_running(e) {
        let blocker = compat::blocker(compat::NOT_RUNNING).expect("NOT_RUNNING has a blocker");
        return fail(Outcome::Failed, &describe(&blocker));
    }
    fail(Outcome::Failed, &error_message(e))
}

pub fn fail(outcome: Outcome, message: &str) -> Outcome {
    eprintln!("owlypost: {message}");
    outcome
}
