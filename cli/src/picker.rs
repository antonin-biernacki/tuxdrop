//! The list of receivers to choose from, updated as they answer.

use std::io::{self, Write};
use std::time::{Duration, Instant};

use crossterm::event::{Event, EventStream, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::{cursor, queue, style, terminal};
use futures_util::StreamExt;
use tuxdrop_common::client::{DaemonProxy, Kind, PeerFoundStream, PeerLostStream, clean};
use tuxdrop_common::i18n::gettext;

use crate::send::BROWSE_SECONDS;

/// When to remind what the device needs, if none answered.
const HINT_AFTER: Duration = Duration::from_secs(10);

/// How often to renew the browse while the user chooses.
const RENEW_EVERY: Duration = Duration::from_secs(BROWSE_SECONDS as u64 / 2);

/// What a device needs to answer, after saying that none did. In English:
/// translated where it shows.
pub const CHECK: &str = tuxdrop_common::client::CHECK_DEVICE;

/// A receiver found by browsing. `name` and `kind` are ready to print.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    pub id: String,
    pub name: String,
    pub kind: Option<&'static str>,
}

impl Peer {
    pub fn new(id: &str, name: &str, model: &str) -> Peer {
        let name = clean(name);
        let kind = Kind::new(model, &name).label(model);
        Peer {
            id: id.to_owned(),
            name: if name.is_empty() {
                gettext("Unnamed device")
            } else {
                name
            },
            kind,
        }
    }
}

/// What the list shows, apart from the terminal.
#[derive(Debug, Default)]
struct List {
    peers: Vec<Peer>,
    selected: usize,
    hint: bool,
}

impl List {
    /// Adds a receiver, or updates it if it is known.
    fn found(&mut self, peer: Peer) {
        match self.peers.iter_mut().find(|p| p.id == peer.id) {
            Some(known) => *known = peer,
            None => self.peers.push(peer),
        }
    }

    /// Removes a receiver, keeping the selection on the same one if it
    /// stays.
    fn lost(&mut self, id: &str) {
        let Some(index) = self.peers.iter().position(|p| p.id == id) else {
            return;
        };
        self.peers.remove(index);
        if index < self.selected || self.selected >= self.peers.len() {
            self.selected = self.selected.saturating_sub(1);
        }
    }

    fn up(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    fn down(&mut self) {
        if self.selected + 1 < self.peers.len() {
            self.selected += 1;
        }
    }

    fn chosen(&self) -> Option<&Peer> {
        self.peers.get(self.selected)
    }

    /// The lines to show, without cut to the terminal's width.
    fn lines(&self) -> Vec<String> {
        let mut lines = vec![gettext("Choose a device and press Enter. Esc cancels.")];
        if self.peers.is_empty() {
            lines.push(format!("  {}", gettext("Looking for nearby devices...")));
            if self.hint {
                // On two lines, to fit narrow terminals.
                let hint = gettext(
                    "No device yet. Check that it is unlocked, with its screen on,\nand that AirDrop is set to Everyone for 10 Minutes.",
                );
                lines.extend(hint.lines().map(|l| format!("  {l}")));
            }
        }
        for (i, peer) in self.peers.iter().enumerate() {
            let mark = if i == self.selected { '>' } else { ' ' };
            match peer.kind {
                Some(kind) => lines.push(format!("{mark} {} ({kind})", peer.name)),
                None => lines.push(format!("{mark} {}", peer.name)),
            }
        }
        lines
    }
}

/// Puts the terminal back as it was, even on an early return.
struct Raw;

impl Raw {
    fn enter() -> io::Result<Raw> {
        terminal::enable_raw_mode()?;
        let _ = queue!(io::stderr(), cursor::Hide);
        Ok(Raw)
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        let _ = queue!(io::stderr(), cursor::Show);
        let _ = io::stderr().flush();
        let _ = terminal::disable_raw_mode();
    }
}

/// Shows the receivers as they answer and lets the user choose one.
/// `None` when the user cancels.
pub async fn pick(
    daemon: &DaemonProxy<'_>,
    known: &[(String, String, String)],
    found: &mut PeerFoundStream,
    lost: &mut PeerLostStream,
) -> io::Result<Option<Peer>> {
    let raw = Raw::enter()?;
    let mut keys = EventStream::new();
    let mut list = List::default();
    for (id, name, model) in known {
        list.found(Peer::new(id, name, model));
    }
    let mut drawn = 0;
    let started = Instant::now();
    let mut renew =
        tokio::time::interval_at(tokio::time::Instant::now() + RENEW_EVERY, RENEW_EVERY);
    let mut tick = tokio::time::interval(Duration::from_secs(1));

    let chosen = loop {
        drawn = draw(&list.lines(), drawn)?;
        tokio::select! {
            signal = found.next() => {
                let Some(signal) = signal else {
                    return Err(io::Error::other("The TuxDrop service stopped."));
                };
                if let Ok(args) = signal.args() {
                    list.found(Peer::new(args.id, args.name, args.model));
                }
            }
            signal = lost.next() => {
                let Some(signal) = signal else {
                    return Err(io::Error::other("The TuxDrop service stopped."));
                };
                if let Ok(args) = signal.args() {
                    list.lost(args.id);
                }
            }
            event = keys.next() => match event {
                Some(Ok(Event::Key(key))) if key.kind != KeyEventKind::Release => match key.code {
                    KeyCode::Up | KeyCode::Char('k') => list.up(),
                    KeyCode::Down | KeyCode::Char('j') => list.down(),
                    KeyCode::Enter => {
                        if let Some(peer) = list.chosen() {
                            break Some(peer.clone());
                        }
                    }
                    KeyCode::Esc | KeyCode::Char('q') => break None,
                    KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        break None;
                    }
                    _ => {}
                },
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(e),
                None => break None,
            },
            _ = renew.tick() => {
                if let Err(e) = daemon.browse(BROWSE_SECONDS).await {
                    return Err(io::Error::other(tuxdrop_common::client::error_message(&e)));
                }
            }
            _ = tick.tick() => list.hint = started.elapsed() >= HINT_AFTER,
        }
    };

    // Leave only the outcome on the screen.
    draw(&[], drawn)?;
    drop(raw);
    match &chosen {
        Some(peer) => eprintln!(
            "{}",
            gettext("Sending to {name}.").replace("{name}", &peer.name)
        ),
        None => eprintln!("{}", gettext("Cancelled.")),
    }
    Ok(chosen)
}

/// Draws `lines` over the `drawn` lines drawn before, and returns how many
/// it drew. The cursor stays at the end of the last line.
fn draw(lines: &[String], drawn: usize) -> io::Result<usize> {
    let mut out = io::stderr();
    let width = terminal::size().map_or(80, |(w, _)| usize::from(w).max(1));
    queue!(out, cursor::MoveToColumn(0))?;
    if drawn > 1 {
        queue!(out, cursor::MoveUp((drawn - 1) as u16))?;
    }
    queue!(out, terminal::Clear(terminal::ClearType::FromCursorDown))?;
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            queue!(out, style::Print("\r\n"))?;
        }
        // Cut to the width, so that no line wraps and the count stays right.
        let cut: String = line.chars().take(width - 1).collect();
        queue!(out, style::Print(cut))?;
    }
    out.flush()?;
    Ok(lines.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer(id: &str) -> Peer {
        Peer::new(id, id, "iPhone13,2")
    }

    #[test]
    fn a_name_of_control_characters_is_unnamed() {
        assert_eq!(Peer::new("a", "\x07", "").name, "Unnamed device");
    }

    #[test]
    fn a_receiver_found_again_is_updated() {
        let mut list = List::default();
        list.found(peer("a"));
        list.found(Peer::new("a", "renamed", ""));
        assert_eq!(list.peers.len(), 1);
        assert_eq!(list.peers[0].name, "renamed");
        assert_eq!(list.peers[0].kind, None);
    }

    #[test]
    fn the_selection_follows_its_receiver() {
        let mut list = List::default();
        for id in ["a", "b", "c"] {
            list.found(peer(id));
        }
        list.down();
        list.down();
        list.lost("a");
        assert_eq!(list.chosen().unwrap().id, "c");
        list.lost("c");
        assert_eq!(list.chosen().unwrap().id, "b");
        list.lost("b");
        assert_eq!(list.chosen(), None);
    }

    #[test]
    fn the_selection_stays_in_the_list() {
        let mut list = List::default();
        list.up();
        list.down();
        assert_eq!(list.selected, 0);
        list.found(peer("a"));
        list.down();
        assert_eq!(list.selected, 0);
    }

    #[test]
    fn the_hint_shows_only_while_empty() {
        let mut list = List {
            hint: true,
            ..List::default()
        };
        assert!(
            list.lines()
                .iter()
                .any(|l| l.contains("Everyone for 10 Minutes"))
        );
        list.found(peer("a"));
        assert_eq!(
            list.lines(),
            [
                "Choose a device and press Enter. Esc cancels.",
                "> a (iPhone)"
            ]
        );
    }
}
