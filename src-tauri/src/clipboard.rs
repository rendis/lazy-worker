//! Copies text to the system clipboard.
//!
//! The webview cannot do it after an awaited call: WKWebView drops the user gesture, so
//! `navigator.clipboard.writeText` fails there. The app writes the text itself.

/// The most text one copy holds, in bytes.
pub const MAX_TEXT: usize = 256 * 1024;

/// Puts `text` on the clipboard, replacing what was there.
pub fn write(text: &str) -> Result<(), &'static str> {
    put(text, false)
}

/// Puts a secret on the clipboard, marked so that no history of the clipboard keeps it.
pub fn write_concealed(text: &str) -> Result<(), &'static str> {
    put(text, true)
}

fn put(text: &str, concealed: bool) -> Result<(), &'static str> {
    if text.len() > MAX_TEXT {
        return Err("badRequest");
    }
    crate::platform::clipboard().write(text, concealed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_over_the_cap_is_refused_before_the_system_sees_it() {
        assert_eq!(write(&"a".repeat(MAX_TEXT + 1)), Err("badRequest"));
    }
}
