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

use clap::{Arg, ArgAction, CommandFactory, FromArgMatches, Parser, Subcommand};
use tuxdrop_common::i18n::gettext;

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

// The help texts are set by `command`, translated.
#[derive(Parser)]
#[command(name = "tuxdrop", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Send {
        #[arg(long, value_name = "NAME")]
        to: Option<String>,
        #[arg(
            value_name = "FILE",
            required_unless_present_any = ["url", "text"],
            conflicts_with_all = ["url", "text"]
        )]
        files: Vec<PathBuf>,
        #[arg(long, value_name = "URL", conflicts_with = "text")]
        url: Option<String>,
        #[arg(long, value_name = "TEXT")]
        text: Option<String>,
        #[arg(short, long)]
        yes: bool,
    },
    Devices {
        #[arg(short, long)]
        yes: bool,
    },
    Status,
    Visible {
        #[arg(long = "for", value_name = "DURATION", value_parser = visibility::parse_duration)]
        duration: Option<u32>,
        #[arg(long, conflicts_with = "duration")]
        until_off: bool,
        #[arg(short, long)]
        yes: bool,
    },
    Stop,
}

/// The command line with its help, translated.
fn command() -> clap::Command {
    let yes = gettext("Don't ask before turning off Wi-Fi");
    let help = |cmd: clap::Command, args: &[(&str, String)]| {
        args.iter().fold(cmd, |cmd, (id, text)| {
            cmd.mut_arg(*id, |a| a.help(text.clone()))
        })
    };
    let cmd = Cli::command()
        .about(gettext(
            "Send files to nearby Apple devices, and receive from them, with TuxDrop",
        ))
        .mut_subcommand("send", |c| {
            let c = c
                .about(gettext("Send files, a link or a text to a nearby device"))
                .after_help(gettext(
                    "\
Without --to, the devices found are listed as they answer: choose one with
the arrow keys and Enter. Ctrl-C cancels.

The device has to be unlocked, with its screen on, and AirDrop set to
Everyone for 10 Minutes.

A link opens in the device's browser. A text goes as a .txt file named after
its first words; with --text -, it is read from the standard input, which
then needs --to:
  wl-paste | tuxdrop send --to \"My iPhone\" --text -

Exit status:
  0    sent
  1    failed
  2    wrong arguments, or no terminal to choose a device in
  3    declined by the device, or not answered in time
  4    no device called NAME was found (with --to)
  130  cancelled",
                ));
            help(
                c,
                &[
                    (
                        "to",
                        gettext(
                            "Send to the device called exactly NAME, case included, without a list",
                        ),
                    ),
                    (
                        "files",
                        gettext("The files to send. Folders can't be sent yet"),
                    ),
                    (
                        "url",
                        gettext("Send a web link (http or https) instead of files"),
                    ),
                    (
                        "text",
                        gettext("Send a text, as a .txt file; - reads it from the standard input"),
                    ),
                    ("yes", yes.clone()),
                ],
            )
        })
        .mut_subcommand("devices", |c| {
            let c = c
                .about(gettext("List the devices nearby, by the name --to expects"))
                .after_help(gettext(
                    "\
Looks for 10 seconds. Each device shows once, by its name, then its kind in
brackets when known. Ctrl-C stops early.",
                ));
            help(c, &[("yes", yes.clone())])
        })
        .mut_subcommand("status", |c| {
            c.about(gettext(
                "Say whether TuxDrop can work, and whether this computer is visible",
            ))
        })
        .mut_subcommand("visible", |c| {
            let c = c
                .about(gettext(
                    "Become visible to nearby devices, so that they can send here",
                ))
                .after_help(gettext(
                    "\
Visible for 10 minutes by default, as in the Quick Settings menu. Incoming
requests show as notifications. Running it again while visible only changes
when it ends.",
                ));
            help(
                c,
                &[
                    (
                        "duration",
                        gettext("Stay visible for DURATION, such as 90s, 10m or 1h"),
                    ),
                    ("until_off", gettext("Stay visible until tuxdrop stop")),
                    ("yes", yes.clone()),
                ],
            )
        })
        .mut_subcommand("stop", |c| c.about(gettext("Stop being visible")));
    let mut cmd = headings(cmd, true);
    // clap adds `help` when building.
    cmd.build();
    cmd.mut_subcommand("help", |c| {
        c.about(gettext(
            "Print this message or the help of the given subcommand(s)",
        ))
    })
}

/// clap's own words in the help, translated: the headings, and the help
/// and version options. Its error messages stay in English.
fn headings(cmd: clap::Command, root: bool) -> clap::Command {
    let mut template = format!(
        "{{before-help}}{{about-with-newline}}\n{} {{usage}}\n",
        gettext("Usage:")
    );
    if cmd.has_subcommands() {
        template += &format!("\n{}\n{{subcommands}}\n", gettext("Commands:"));
    }
    if cmd.get_positionals().next().is_some() {
        template += &format!("\n{}\n{{positionals}}\n", gettext("Arguments:"));
    }
    template += &format!("\n{}\n{{options}}{{after-help}}", gettext("Options:"));
    let mut cmd = cmd.help_template(template).disable_help_flag(true).arg(
        Arg::new("help")
            .short('h')
            .long("help")
            .action(ArgAction::Help)
            .help(gettext("Print help")),
    );
    if root {
        cmd = cmd.disable_version_flag(true).arg(
            Arg::new("version")
                .short('V')
                .long("version")
                .action(ArgAction::Version)
                .help(gettext("Print version")),
        );
    }
    cmd.mut_subcommands(|c| headings(c, false))
}

fn main() -> ExitCode {
    tuxdrop_common::i18n::init();
    let cli = match Cli::from_arg_matches(&command().get_matches()) {
        Ok(cli) => cli,
        Err(e) => e.exit(),
    };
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
        Command::Send {
            to,
            files,
            url,
            text,
            yes,
        } => {
            let what = match (url, text) {
                (Some(url), _) => send::What::Url(url),
                (None, Some(text)) => send::What::Text(text),
                (None, None) => send::What::Files(files),
            };
            runtime.block_on(send::run(what, to, yes))
        }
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
