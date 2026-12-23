//! What the installed macOS app says about itself.

/// The identifier in the `Info.plist` of the bundle this program runs from. sshd starts the helper outside Tauri, so it is
/// read here.
pub fn installed_identifier() -> Option<String> {
    let program = std::env::current_exe().ok()?.canonicalize().ok()?;
    let facts = plist::Value::from_file(program.parent()?.parent()?.join("Info.plist")).ok()?;
    Some(facts.as_dictionary()?.get("CFBundleIdentifier")?.as_string()?.to_owned())
}
