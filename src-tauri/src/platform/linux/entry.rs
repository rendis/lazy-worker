//! What the app writes in an entry of the desktop (`.desktop`).

pub const GROUP: &str = "Desktop Entry";

/// A command line for `Exec`, where each word is read back exactly.
pub fn command<'a>(words: impl IntoIterator<Item = &'a str>) -> String {
    let quoted = words.into_iter().map(|word| {
        let mut out = String::from("\"");
        for character in word.chars() {
            match character {
                '"' | '`' | '$' | '\\' => out.extend(['\\', character]),
                // A percent sign starts a field, such as the files to open.
                '%' => out.push_str("%%"),
                character => out.push(character),
            }
        }
        out + "\""
    });
    quoted.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_of_a_command_is_read_back_exactly() {
        assert_eq!(command(["/usr/bin/lazy-worker", "--at-login"]), r#""/usr/bin/lazy-worker" "--at-login""#);
        assert_eq!(command([r#"/a b/$x`"%\"#]), r#""/a b/\$x\`\"%%\\""#);
    }
}
