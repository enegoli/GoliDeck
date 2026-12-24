//! Log message sanitization to prevent log injection via newlines or control bytes.

/// Unicode line breaks and the invisible marks that change the direction of text.
fn breaks_or_reorders(c: char) -> bool {
    matches!(
        c,
        '\u{2028}' | '\u{2029}' | '\u{061C}' | '\u{200E}' | '\u{200F}'
            | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// Replaces newlines, control characters and invisible direction marks so each log
/// call emits strictly one line that reads the way it was written.
pub fn sanitize_log_message(msg: &str) -> String {
    let mut out = String::with_capacity(msg.len());
    for c in msg.chars() {
        match c {
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push(' '),
            c if c.is_control() || breaks_or_reorders(c) => out.push('?'),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_newlines_and_controls() {
        assert_eq!(
            sanitize_log_message("ok\n[9999] forged\r\n\x07"),
            "ok\\n[9999] forged\\r\\n?"
        );
    }
}
