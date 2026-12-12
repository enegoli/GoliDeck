//! Log message sanitization to prevent log injection via newlines or control bytes.

/// Replaces newlines and other ASCII control characters so each log call emits
/// strictly one printable line.
pub fn sanitize_log_message(msg: &str) -> String {
    let mut out = String::with_capacity(msg.len());
    for c in msg.chars() {
        match c {
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push(' '),
            c if c.is_control() => out.push('?'),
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
