//! What can be sent besides files: a link, or a text, which goes as a
//! `.txt` file, as an iPhone sends a text selection.

use std::fs::File;
use std::io::{Seek, Write};

use crate::i18n::gettext;

/// The longest link sent, in bytes.
pub const MAX_URL_BYTES: usize = 2048;

/// The longest text sent, in bytes.
pub const MAX_TEXT_BYTES: usize = 1_000_000;

/// Starts a text file, to say that it is in UTF-8: without it, Files on an
/// iPhone guesses another encoding, and shows "oe" ligatures and accents
/// wrong.
const UTF8_BOM: &[u8] = b"\xef\xbb\xbf";

/// The most characters of a text kept in its file's name.
const NAME_CHARS: usize = 30;

/// A web link to send, without the spaces around it: `http` or `https`,
/// and nothing else, as only those open in a browser.
pub fn check_url(raw: &str) -> Result<String, String> {
    let url = raw.trim();
    let invalid = || {
        gettext("{url} is not a web link: it has to start with http:// or https://.")
            .replace("{url}", &format!("{:?}", crate::text::shorten(url, 80)))
    };
    if url.len() > MAX_URL_BYTES {
        return Err(gettext("The link is longer than {max} bytes.")
            .replace("{max}", &MAX_URL_BYTES.to_string()));
    }
    if url
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || crate::text::is_format(c))
    {
        return Err(invalid());
    }
    let lower = url.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .ok_or_else(invalid)?;
    if rest.is_empty() || rest.starts_with('/') {
        return Err(invalid());
    }
    Ok(url.to_owned())
}

/// The name a text is sent under: its first words, else "Text", with
/// `.txt`.
pub fn text_file_name(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    // Only what a file name can hold, and shows the same everywhere.
    let words: Vec<String> = line
        .split_whitespace()
        .map(|w| {
            w.chars()
                .filter(|c| !c.is_control() && !crate::text::is_format(*c))
                .map(|c| {
                    if matches!(c, '/' | '\\' | ':') {
                        '-'
                    } else {
                        c
                    }
                })
                .collect::<String>()
        })
        .filter(|w| !w.is_empty())
        .collect();
    let mut name = String::new();
    for word in words {
        let len = name.chars().count();
        let sep = usize::from(!name.is_empty());
        if len + sep + word.chars().count() > NAME_CHARS {
            // A first word too long is cut; later ones are left out.
            if name.is_empty() {
                name = word.chars().take(NAME_CHARS).collect();
            }
            break;
        }
        if sep == 1 {
            name.push(' ');
        }
        name.push_str(&word);
    }
    // Not hidden on the receiver, and not only dots.
    let name = name.trim_start_matches('.').trim();
    let name = if name.is_empty() {
        gettext("Text")
    } else {
        name.to_owned()
    };
    format!("{name}.txt")
}

/// `text` in a file of its own, in memory, and the name it is sent under.
pub fn text_file(text: &str) -> Result<(String, File), String> {
    if text.trim().is_empty() {
        return Err(gettext("The text is empty."));
    }
    if text.len() > MAX_TEXT_BYTES {
        return Err(too_long());
    }
    memory_file(text_file_name(text), &[UTF8_BOM, text.as_bytes()])
}

/// A file in memory, with `parts` in it one after the other, and the name
/// it is sent under. It goes away once sent.
pub fn memory_file(name: String, parts: &[&[u8]]) -> Result<(String, File), String> {
    let failed = |e: std::io::Error| {
        gettext("Can't keep what is sent in memory: {error}").replace("{error}", &e.to_string())
    };
    let fd = rustix::fs::memfd_create("tuxdrop-send", rustix::fs::MemfdFlags::CLOEXEC)
        .map_err(|e| failed(e.into()))?;
    let mut file = File::from(fd);
    for part in parts {
        file.write_all(part).map_err(failed)?;
    }
    file.rewind().map_err(failed)?;
    Ok((name, file))
}

/// Says that a text is longer than one sending takes.
pub fn too_long() -> String {
    gettext("The text is longer than {max}.")
        .replace("{max}", &crate::text::size(MAX_TEXT_BYTES as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_links_only() {
        assert_eq!(
            check_url("  https://example.com/a?b=c \n"),
            Ok("https://example.com/a?b=c".into())
        );
        assert!(check_url("HTTP://example.com").is_ok());
        for bad in [
            "",
            "example.com",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://",
            "https:///x",
            "https://a b",
            "https://a\u{202E}b",
            "https://a\nhttps://b",
        ] {
            assert!(check_url(bad).is_err(), "{bad:?}");
        }
        assert!(check_url(&format!("https://{}", "a".repeat(MAX_URL_BYTES))).is_err());
    }

    #[test]
    fn text_names_from_the_first_words() {
        assert_eq!(
            text_file_name("Liste de courses\npain, lait"),
            "Liste de courses.txt"
        );
        assert_eq!(text_file_name("\n\n  Bonjour  "), "Bonjour.txt");
        assert_eq!(
            text_file_name("Une phrase bien plus longue que trente caracteres"),
            "Une phrase bien plus longue.txt"
        );
        assert_eq!(
            text_file_name(&"x".repeat(50)),
            format!("{}.txt", "x".repeat(30))
        );
        assert_eq!(text_file_name("a/b ../c"), "a-b ..-c.txt");
        assert_eq!(text_file_name("...hidden"), "hidden.txt");
        assert_eq!(text_file_name("   "), "Text.txt");
        assert_eq!(text_file_name("\u{202E}"), "Text.txt");
    }

    #[test]
    fn texts_go_to_a_file_in_memory() {
        use std::io::Read;
        let (name, mut file) = text_file("Hello\n").unwrap();
        assert_eq!(name, "Hello.txt");
        let mut read = Vec::new();
        file.read_to_end(&mut read).unwrap();
        assert_eq!(read, b"\xef\xbb\xbfHello\n");
        assert!(file.metadata().unwrap().is_file());
        assert!(text_file(" \n").is_err());
        assert!(text_file(&"a".repeat(MAX_TEXT_BYTES + 1)).is_err());
    }
}
