//! `tuxdrop`, the command line of TuxDrop.
//!
//! It goes through the session daemon, like the rest of TuxDrop, so it
//! never takes the radio itself.

mod daemon;
mod devices;
mod picker;
mod send;
mod visibility;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// How a command ends, as its exit code. Only `send` uses them all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Success = 0,
    Failed = 1,
    Usage = 2,
    Declined = 3,
    NotFound = 4,
    Cancelled = 130,
}

#[derive(Parser)]
#[command(
    name = "tuxdrop",
    version,
    about = "Send files to nearby Apple devices, and receive from them, with TuxDrop"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Send files to a nearby device
    #[command(after_help = "\
Without --to, the devices found are listed as they answer: choose one with
the arrow keys and Enter. Ctrl-C cancels.

The device has to be unlocked, with its screen on, and AirDrop set to
Everyone for 10 Minutes.

Exit status:
  0    sent
  1    failed
  2    wrong arguments, or no terminal to choose a device in
  3    declined by the device, or not answered in time
  4    no device called NAME was found (with --to)
  130  cancelled")]
    Send {
        /// Send to the device called exactly NAME, case included, without a list
        #[arg(long, value_name = "NAME")]
        to: Option<String>,
        /// The files to send. Folders can't be sent yet
        #[arg(required = true, value_name = "FILE")]
        files: Vec<PathBuf>,
        /// Don't ask before turning off Wi-Fi
        #[arg(short, long)]
        yes: bool,
    },
    /// List the devices nearby, by the name --to expects
    #[command(after_help = "\
Looks for 10 seconds. Each device shows once, by its name, then its kind in
brackets when known. Ctrl-C stops early.")]
    Devices {
        /// Don't ask before turning off Wi-Fi
        #[arg(short, long)]
        yes: bool,
    },
    /// Say whether TuxDrop can work, and whether this computer is visible
    Status,
    /// Become visible to nearby devices, so that they can send here
    #[command(after_help = "\
Visible for 10 minutes by default, as in the Quick Settings menu. Incoming
requests show as notifications. Running it again while visible only changes
when it ends.")]
    Visible {
        /// Stay visible for DURATION, such as 90s, 10m or 1h
        #[arg(long = "for", value_name = "DURATION", value_parser = visibility::parse_duration)]
        duration: Option<u32>,
        /// Stay visible until tuxdrop stop
        #[arg(long, conflicts_with = "duration")]
        until_off: bool,
        /// Don't ask before turning off Wi-Fi
        #[arg(short, long)]
        yes: bool,
    },
    /// Stop being visible
    Stop,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("tuxdrop: {e}");
            return ExitCode::from(Outcome::Failed as u8);
        }
    };
    let outcome = match cli.command {
        Command::Send { to, files, yes } => runtime.block_on(send::run(files, to, yes)),
        Command::Devices { yes } => runtime.block_on(devices::run(yes)),
        Command::Status => runtime.block_on(visibility::status()),
        Command::Visible {
            duration,
            until_off,
            yes,
        } => {
            let seconds = if until_off {
                0
            } else {
                duration.unwrap_or(visibility::DEFAULT_SECONDS)
            };
            runtime.block_on(visibility::visible(seconds, yes))
        }
        Command::Stop => runtime.block_on(visibility::stop()),
    };
    ExitCode::from(outcome as u8)
}
