//! `owlypost`, the command line of OwlyPost.
//!
//! It goes through the session daemon, like the rest of OwlyPost, so it
//! never takes the radio itself.

mod picker;
mod send;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// How `owlypost send` ends, as its exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Sent = 0,
    Failed = 1,
    Usage = 2,
    Declined = 3,
    NotFound = 4,
    Cancelled = 130,
}

#[derive(Parser)]
#[command(
    name = "owlypost",
    version,
    about = "Send files to nearby Apple devices with OwlyPost"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Send files or folders to a nearby device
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
        /// The files and folders to send
        #[arg(required = true, value_name = "FILE")]
        files: Vec<PathBuf>,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("owlypost: {e}");
            return ExitCode::from(Outcome::Failed as u8);
        }
    };
    let outcome = match cli.command {
        Command::Send { to, files } => runtime.block_on(send::run(files, to)),
    };
    ExitCode::from(outcome as u8)
}
