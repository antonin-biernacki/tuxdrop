//! Checks on text that can come from someone else: another device, or any
//! program of the session through the settings.

/// Whether `c` is invisible but changes how text around it shows: a format
/// character (Unicode category Cf, as U+202E, which writes the rest from
/// right to left, or U+200B, a space of no width) or a line or paragraph
/// separator (Zl, Zp). `rapport<U+202E>fdp.exe` shows as `rapportexe.pdf`.
pub fn is_format(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{0600}'..='\u{0605}'
            | '\u{061C}'
            | '\u{06DD}'
            | '\u{070F}'
            | '\u{0890}'..='\u{0891}'
            | '\u{08E2}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{110BD}'
            | '\u{110CD}'
            | '\u{13430}'..='\u{1343F}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0001}'
            | '\u{E0020}'..='\u{E007F}'
    )
}

/// At most `max` characters of `text`, for a log: a value set by someone
/// else can be megabytes long.
pub fn shorten(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}... ({} bytes)", &text[..end], text.len()),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_characters_are_found() {
        for c in [
            '\u{202E}',
            '\u{200B}',
            '\u{2028}',
            '\u{2029}',
            '\u{FEFF}',
            '\u{061C}',
            '\u{E0041}',
        ] {
            assert!(is_format(c), "{:04X}", c as u32);
        }
        for c in ['a', ' ', '\u{e9}', '\u{1F600}', '\u{200A}', '\u{3000}'] {
            assert!(!is_format(c), "{:04X}", c as u32);
        }
    }

    #[test]
    fn long_text_is_shortened() {
        assert_eq!(shorten("short", 10), "short");
        assert_eq!(shorten(&"\u{e9}".repeat(5), 5), "\u{e9}".repeat(5));
        assert_eq!(
            shorten(&"\u{e9}".repeat(6), 5),
            format!("{}... (12 bytes)", "\u{e9}".repeat(5))
        );
    }
}
