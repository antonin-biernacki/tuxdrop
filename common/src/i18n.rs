//! Translations, with gettext. The sources are in English; `po/` holds the
//! other languages, built and installed by Meson.

pub use gettextrs::{gettext, ngettext};

/// The gettext domain, the same for every component.
pub const DOMAIN: &str = "tuxdrop";

/// Where Meson installs the translations, given by `build-aux/cargo-build.sh`.
const LOCALEDIR: &str = env!("TUXDROP_LOCALEDIR");

/// Sets the locale from the environment and loads the translations. To call
/// first in `main`, before any other thread starts.
pub fn init() {
    // SAFETY: setlocale is not thread-safe. This runs at the start of main,
    // before the program starts any thread.
    #[allow(unsafe_code)]
    unsafe {
        gettextrs::setlocale(gettextrs::LocaleCategory::LcAll, "");
    }
    // Without translations, the English texts show: nothing to report.
    let _ = gettextrs::bindtextdomain(DOMAIN, LOCALEDIR);
    let _ = gettextrs::bind_textdomain_codeset(DOMAIN, "UTF-8");
    let _ = gettextrs::textdomain(DOMAIN);
}

/// Marks a constant for translation, without translating it: `gettext` is
/// called where it shows.
pub const fn n_(msgid: &str) -> &str {
    msgid
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::Path;

    /// The literals marked in Rust source, escapes as written.
    fn marked(source: &str) -> Vec<String> {
        let mut found = Vec::new();
        for marker in ["gettext(", "n_("] {
            let mut rest = source;
            while let Some(at) = rest.find(marker) {
                let before = rest[..at].chars().last();
                rest = &rest[at + marker.len()..];
                // `ngettext(` holds `gettext(`, and `fn n_(` is no call.
                if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    if marker == "gettext(" && before == Some('n') {
                        // ngettext: its first argument is the msgid.
                    } else {
                        continue;
                    }
                }
                let Some(text) = rest.trim_start().strip_prefix('"') else {
                    continue;
                };
                let mut literal = String::new();
                let mut chars = text.chars();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => match chars.next() {
                            // A line continuation: the newline and the
                            // spaces after it are dropped.
                            Some('\n') => {
                                let left: String = chars.clone().collect();
                                let trimmed = left.trim_start();
                                chars = text[text.len() - trimmed.len()..].chars();
                            }
                            Some(e) => {
                                literal.push('\\');
                                literal.push(e);
                            }
                            None => break,
                        },
                        // A line break in the source is \n in a .po file.
                        '\n' => literal.push_str("\\n"),
                        c => literal.push(c),
                    }
                }
                found.push(literal);
            }
        }
        found
    }

    /// The msgids of a .po file, escapes as written.
    fn msgids(po: &str) -> HashSet<String> {
        let mut ids = HashSet::new();
        let mut current: Option<String> = None;
        for line in po.lines() {
            if let Some(rest) = line.strip_prefix("msgid ") {
                current = Some(rest.trim_matches('"').to_owned());
            } else if line.starts_with('"') {
                if let Some(id) = &mut current {
                    id.push_str(line.trim_matches('"'));
                }
            } else if let Some(id) = current.take() {
                ids.insert(id);
            }
        }
        ids
    }

    #[test]
    fn every_marked_text_is_translated() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let french = msgids(&std::fs::read_to_string(root.join("po/fr.po")).unwrap());
        let listed = std::fs::read_to_string(root.join("po/POTFILES")).unwrap();
        let mut missing = Vec::new();
        for crate_dir in ["cli", "common", "daemon", "window"] {
            for entry in std::fs::read_dir(root.join(crate_dir).join("src")).unwrap() {
                let path = entry.unwrap().path();
                if path.extension().is_none_or(|e| e != "rs") || path.ends_with("i18n.rs") {
                    continue;
                }
                let source = std::fs::read_to_string(&path).unwrap();
                let relative = format!(
                    "{crate_dir}/src/{}",
                    path.file_name().unwrap().to_string_lossy()
                );
                for text in marked(&source) {
                    if !listed.lines().any(|l| l == relative) {
                        missing.push(format!("{relative} is not in po/POTFILES"));
                    }
                    if !french.contains(&text) {
                        missing.push(format!("{relative}: {text:?}"));
                    }
                }
            }
        }
        missing.dedup();
        assert!(
            missing.is_empty(),
            "not in po/fr.po:\n{}",
            missing.join("\n")
        );
    }
}
