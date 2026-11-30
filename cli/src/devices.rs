//! `tuxdrop devices`: the devices nearby, by the name `--to` expects.

use std::collections::HashSet;
use std::time::Duration;

use futures_util::StreamExt;

use crate::Outcome;
use crate::daemon::{self, stopped};
use crate::picker::{CHECK, Peer};
use tuxdrop_common::i18n::gettext;

/// How long `tuxdrop devices` looks.
pub const SECONDS: u32 = 10;

pub async fn run(yes: bool) -> Outcome {
    let daemon = match daemon::ready().await {
        Ok(daemon) => daemon,
        Err(outcome) => return outcome,
    };
    if let Err(outcome) = daemon::bluetooth_ready(&daemon).await {
        return outcome;
    }
    if let Err(outcome) =
        daemon::confirm_wifi(&daemon, tuxdrop_common::wifi::WHILE_SENDING, yes).await
    {
        return outcome;
    }
    // Subscribe before browsing, so that no device is missed.
    let mut found = match daemon.receive_peer_found().await {
        Ok(found) => found,
        Err(e) => return daemon::failed(&e),
    };
    if let Err(e) = daemon.browse(SECONDS).await {
        return daemon::failed(&e);
    }
    eprintln!(
        "{}",
        gettext("Looking for nearby devices for {seconds} s...")
            .replace("{seconds}", &SECONDS.to_string())
    );

    // Each device once, even if it is found again under a new name.
    let mut seen = HashSet::new();
    let mut show = |id: &str, name: &str, model: &str| {
        if seen.insert(id.to_owned()) {
            let peer = Peer::new(id, name, model);
            match peer.kind {
                Some(kind) => println!("{}  ({kind})", peer.name),
                None => println!("{}", peer.name),
            }
        }
    };
    // Those an earlier browse, still running, already found.
    match daemon.peers().await {
        Ok(known) => {
            for (id, name, model) in &known {
                show(id, name, model);
            }
        }
        Err(e) => {
            let _ = daemon.browse(0).await;
            return daemon::failed(&e);
        }
    }
    let listing = async {
        while let Some(signal) = found.next().await {
            let Ok(args) = signal.args() else { continue };
            show(args.id, args.name, args.model);
        }
        stopped()
    };
    tokio::select! {
        outcome = listing => return outcome,
        () = tokio::time::sleep(Duration::from_secs(SECONDS.into())) => {}
        _ = tokio::signal::ctrl_c() => {
            let _ = daemon.browse(0).await;
            return Outcome::Cancelled;
        }
    }
    if seen.is_empty() {
        eprintln!(
            "{}",
            gettext("No device found. {check}").replace("{check}", &gettext(CHECK))
        );
    }
    Outcome::Success
}
