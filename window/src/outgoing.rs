//! What the window sends, and the card that shows it above the devices.

use adw::prelude::*;
use gtk::gio;
use tuxdrop_common::i18n::ngettext;

/// What to send.
#[derive(Debug, Clone)]
pub enum Outgoing {
    /// Absolute paths, opened when sending.
    Files(Vec<String>),
}

impl Outgoing {
    /// The row that shows it: an icon, what it is, and its size.
    pub fn row(&self) -> adw::ActionRow {
        let row = adw::ActionRow::builder()
            .use_markup(false)
            .activatable(false)
            .build();
        match self {
            Outgoing::Files(paths) => {
                let size: u64 = paths
                    .iter()
                    .filter_map(|p| std::fs::metadata(p).ok())
                    .map(|m| m.len())
                    .sum();
                let size = tuxdrop_common::text::size(size);
                let names: Vec<String> = paths.iter().map(|p| file_name(p)).collect();
                if let [path] = paths.as_slice() {
                    row.set_title(&names[0]);
                    row.set_subtitle(&size);
                    row.add_prefix(&type_icon(path));
                } else {
                    let n = u32::try_from(paths.len()).unwrap_or(u32::MAX);
                    row.set_title(
                        &ngettext("{n} file ({size})", "{n} files ({size})", n)
                            .replace("{n}", &n.to_string())
                            .replace("{size}", &size),
                    );
                    row.set_subtitle(&names.join(", "));
                    row.set_subtitle_lines(1);
                    row.add_prefix(&gtk::Image::from_icon_name("text-x-generic-symbolic"));
                }
            }
        }
        row
    }
}

fn file_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The symbolic icon of a file's type, guessed from its name.
fn type_icon(path: &str) -> gtk::Image {
    let (kind, _) = gio::content_type_guess(Some(path), None);
    gtk::Image::from_gicon(&gio::content_type_get_symbolic_icon(&kind))
}
