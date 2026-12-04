//! Reaching the session daemon, and what to say when it can't help.

use tuxdrop_common::client::{DaemonProxy, error_message, not_running};
use tuxdrop_common::compat::{self, Blocker};
use tuxdrop_common::i18n::gettext;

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
            eprintln!("tuxdrop: {}", describe(&blocker));
            Err(Outcome::Failed)
        }
    }
}

/// The reason, and where to read more on the next line.
pub fn describe(blocker: &Blocker) -> String {
    match &blocker.help {
        Some(help) => format!(
            "{}\n{}",
            blocker.message(),
            gettext("See {url}").replace("{url}", help)
        ),
        None => blocker.message(),
    }
}

/// Before taking the radio: when that turns off the Wi-Fi connection that
/// is up, says so, and asks first in a terminal, unless `yes` or the
/// setting says not to. Never a window: this is the command line. Without a
/// terminal, as in a script, it only says so. `sentence` is in English.
pub async fn confirm_wifi(
    daemon: &DaemonProxy<'_>,
    sentence: &str,
    yes: bool,
) -> Result<(), Outcome> {
    use std::io::{BufRead, IsTerminal, Write};
    if !tuxdrop_common::wifi::turns_off(daemon)
        .await
        .unwrap_or(false)
    {
        return Ok(());
    }
    let interactive = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    let sentence = gettext(sentence);
    if yes || !interactive || !tuxdrop_common::wifi::asks() {
        eprintln!("{sentence}");
        return Ok(());
    }
    eprint!("{sentence}\n{} ", gettext("Continue? [y/N]"));
    let _ = std::io::stderr().flush();
    let mut answer = String::new();
    let _ = std::io::stdin().lock().read_line(&mut answer);
    if yes_answer(&answer) {
        Ok(())
    } else {
        eprintln!(
            "{}",
            gettext(
                "Cancelled. Use --yes not to be asked, or turn the warning off in the settings."
            )
        );
        Err(Outcome::Cancelled)
    }
}

/// Whether `answer` says yes: "y" or "yes", or the translated words.
fn yes_answer(answer: &str) -> bool {
    let answer = answer.trim().to_lowercase();
    // TRANSLATORS: the answers to "Continue? [y/N]" that mean yes, separated
    // by "|". "y" and "yes" are always understood.
    let words = gettext("y|yes");
    ["y", "yes"].contains(&answer.as_str()) || words.split('|').any(|w| w == answer)
}

/// Before looking for devices: stops with one sentence when Bluetooth can't
/// be used. A daemon that doesn't say counts as usable: browsing then says
/// what is wrong.
pub async fn bluetooth_ready(daemon: &DaemonProxy<'_>) -> Result<(), Outcome> {
    let Ok(state) = daemon.bluetooth().await else {
        return Ok(());
    };
    match tuxdrop_common::bluetooth::blocker(&state) {
        None => Ok(()),
        Some(blocker) => Err(fail(Outcome::Failed, &describe(&blocker))),
    }
}

/// Says that the daemon stopped, which ends any command that waits on it.
pub fn stopped() -> Outcome {
    fail(Outcome::Failed, &gettext("The TuxDrop service stopped."))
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
    eprintln!("tuxdrop: {message}");
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_yes_answers_continue() {
        for answer in ["y\n", "Y\n", "yes\n", " YES \n", "Yes"] {
            assert!(yes_answer(answer), "{answer:?}");
        }
        for answer in ["", "\n", "n\n", "no\n", "yess\n", "ye\n", "y y\n", "|\n"] {
            assert!(!yes_answer(answer), "{answer:?}");
        }
    }
}
