//! What the window sends, and the card that shows it above the devices:
//! files given to the window, or what the clipboard holds.

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use tuxdrop_common::i18n::{gettext, ngettext};
use tuxdrop_common::share;

/// The size of the image shown in the card, in pixels.
const THUMBNAIL: i32 = 48;

/// The most characters of each line of a text shown in the card.
const LINE_CHARS: usize = 200;

/// What to send.
#[derive(Debug, Clone)]
pub enum Outgoing {
    /// The clipboard is being read: nothing to send yet.
    Reading,
    /// Absolute paths, opened when sending.
    Files(Vec<String>),
    /// A web link.
    Url(String),
    /// A text, sent as a `.txt` file called `name`.
    Text { text: String, name: String },
    /// An image, as PNG.
    Image {
        png: glib::Bytes,
        width: i32,
        height: i32,
    },
}

impl Outgoing {
    /// Whether there is something to send.
    pub fn ready(&self) -> bool {
        !matches!(self, Outgoing::Reading)
    }

    /// The name an image is sent under.
    pub fn image_name() -> String {
        format!("{}.png", gettext("Image"))
    }

    /// The row that shows it: an icon, what it is, and its size.
    pub fn row(&self) -> adw::ActionRow {
        let row = adw::ActionRow::builder()
            .use_markup(false)
            .activatable(false)
            .build();
        match self {
            Outgoing::Reading => {
                row.set_title(&gettext("Reading the clipboard..."));
                row.add_prefix(
                    &adw::Spinner::builder()
                        .width_request(16)
                        .height_request(16)
                        .build(),
                );
            }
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
            Outgoing::Url(url) => {
                row.set_title(url);
                row.set_title_lines(1);
                row.set_subtitle(&gettext("Link"));
                row.add_prefix(&gtk::Image::from_icon_name(&format!(
                    "{}-link-symbolic",
                    tuxdrop_common::APP_ID
                )));
            }
            Outgoing::Text { text, name } => {
                row.set_title(&first_lines(text));
                row.set_title_lines(2);
                row.set_subtitle(&gettext("Text, sent as {name}").replace("{name}", name));
                row.add_prefix(&gtk::Image::from_icon_name("text-x-generic-symbolic"));
            }
            Outgoing::Image { png, width, height } => {
                row.set_title(&gettext("Image"));
                row.set_subtitle(
                    &gettext("{width} x {height}, sent as {name}")
                        .replace("{width}", &width.to_string())
                        .replace("{height}", &height.to_string())
                        .replace("{name}", &Self::image_name()),
                );
                if let Ok(texture) = gdk::Texture::from_bytes(png) {
                    let picture = gtk::Picture::builder()
                        .paintable(&texture)
                        .content_fit(gtk::ContentFit::Cover)
                        .width_request(THUMBNAIL)
                        .height_request(THUMBNAIL)
                        .valign(gtk::Align::Center)
                        .css_classes(["card"])
                        .overflow(gtk::Overflow::Hidden)
                        .margin_top(6)
                        .margin_bottom(6)
                        .build();
                    row.add_prefix(&picture);
                }
            }
        }
        row
    }

    /// What the clipboard holds: files copied in Files, an image, the paths
    /// of files, a single web link, or a text. The window has to have the focus: a Wayland
    /// client only sees the clipboard then.
    pub async fn from_clipboard(clipboard: &gdk::Clipboard) -> Result<Outgoing, String> {
        let formats = clipboard.formats();
        let unreadable = |e: glib::Error| {
            gettext("The clipboard can't be read: {error}").replace("{error}", e.message())
        };
        // Files first: Files also copies their paths as text.
        if formats.contains_type(gdk::FileList::static_type()) {
            let value = clipboard
                .read_value_future(gdk::FileList::static_type(), glib::Priority::DEFAULT)
                .await
                .map_err(unreadable)?;
            let files = value
                .get::<gdk::FileList>()
                .map(|list| list.files())
                .unwrap_or_default();
            if !files.is_empty() {
                return Ok(Outgoing::Files(local_paths(&files)?));
            }
        }
        if formats.contains_type(gdk::Texture::static_type())
            && let Some(texture) = clipboard.read_texture_future().await.map_err(unreadable)?
        {
            return Ok(Outgoing::Image {
                png: texture.save_to_png_bytes(),
                width: texture.width(),
                height: texture.height(),
            });
        }
        let text = if formats.contains_type(glib::GString::static_type())
            || formats.contain_mime_type("text/plain")
            || formats.contain_mime_type("text/plain;charset=utf-8")
        {
            clipboard
                .read_text_future()
                .await
                .map_err(unreadable)?
                .map(|t| t.to_string())
                .unwrap_or_default()
        } else {
            String::new()
        };
        if text.trim().is_empty() {
            return Err(gettext("The clipboard is empty."));
        }
        if let Some(files) = files_in_text(&text) {
            return Ok(Outgoing::Files(local_paths(&files)?));
        }
        if let Ok(url) = share::check_url(&text) {
            return Ok(Outgoing::Url(url));
        }
        if text.len() > share::MAX_TEXT_BYTES {
            return Err(share::too_long());
        }
        let name = share::text_file_name(&text);
        Ok(Outgoing::Text { text, name })
    }
}

/// The files a text names, when it holds nothing else: one absolute path or
/// `file://` address per line, all of existing files. Files copies the paths
/// as text too, and a clipboard manager may keep only that text: picked from
/// its history, copied files come back as their paths.
fn files_in_text(text: &str) -> Option<Vec<gio::File>> {
    let files = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|line| {
            let file = if line.starts_with('/') {
                gio::File::for_path(line)
            } else if line.starts_with("file:///") {
                gio::File::for_uri(line)
            } else {
                return None;
            };
            file.path().is_some_and(|p| p.is_file()).then_some(file)
        })
        .collect::<Option<Vec<_>>>()?;
    (!files.is_empty()).then_some(files)
}

/// The first two lines of a text that aren't empty, to show: without
/// control characters, and not too long.
fn first_lines(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(2)
        .map(|l| {
            l.chars()
                .filter(|c| !c.is_control() && !tuxdrop_common::text::is_format(*c))
                .take(LINE_CHARS)
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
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

/// The paths of the files to send: local, in UTF-8, and not folders, which
/// can't be sent yet. The files are opened when sending.
pub fn local_paths(files: &[gio::File]) -> Result<Vec<String>, String> {
    if files.len() > tuxdrop_common::client::MAX_FILES {
        return Err(tuxdrop_common::client::too_many(files.len()));
    }
    files
        .iter()
        .map(|file| {
            let path = file.path().ok_or_else(|| {
                gettext("{file} is not on this computer. Only local files can be sent.")
                    .replace("{file}", &file.uri())
            })?;
            if path.is_dir() {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                return Err(gettext(
                    "{name} is a folder. Folders can't be sent yet. Send the files in it.",
                )
                .replace("{name}", &name));
            }
            if !path.is_file() {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                return Err(gettext("{name} is not a file.").replace("{name}", &name));
            }
            path.into_os_string().into_string().map_err(|path| {
                gettext("{file} has a name that can't be sent.")
                    .replace("{file}", &path.to_string_lossy())
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_of_existing_files_are_files() {
        let dir = std::env::temp_dir().join(format!("tuxdrop-paths-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let photo = dir.join("IMG 1 (1).jpg");
        let other = dir.join("b.png");
        std::fs::write(&photo, "a").unwrap();
        std::fs::write(&other, "b").unwrap();
        let (a, b) = (photo.to_str().unwrap(), other.to_str().unwrap());
        let found = |text: &str| {
            files_in_text(text)
                .map(|files| files.iter().map(|f| f.path().unwrap()).collect::<Vec<_>>())
        };

        assert_eq!(found(a), Some(vec![photo.clone()]));
        assert_eq!(
            found(&format!("{a}\n{b}\n")),
            Some(vec![photo.clone(), other.clone()])
        );
        let uri = gio::File::for_path(&photo).uri();
        assert_eq!(found(&uri), Some(vec![photo.clone()]));

        // Anything else stays a text.
        for text in [
            String::new(),
            "b.png".into(),
            format!("See {a}"),
            format!("{a}\nand a note"),
            format!("{a}.gone"),
            dir.to_str().unwrap().into(),
            "https://example.com/b.png".into(),
        ] {
            assert_eq!(found(&text), None, "{text:?}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
