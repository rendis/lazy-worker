//! The applications installed on this Mac, from their bundles.

use crate::platform::{AppId, InstalledApp};
use plist::{Dictionary, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// The folders that hold applications. A plain folder inside the first one is read too.
const SYSTEM_FOLDERS: [&str; 4] = [
    "/Applications",
    "/Applications/Utilities",
    "/System/Applications",
    "/System/Applications/Utilities",
];
/// A folder with more entries than this is read only up to it.
const MAX_ENTRIES: usize = 4000;
/// An `Info.plist` larger than this is not an application's.
const MAX_PLIST: u64 = 1024 * 1024;

/// Every application, in the order of the folders.
pub fn scan(home: Option<&Path>) -> Vec<InstalledApp> {
    let mut roots: Vec<(PathBuf, bool)> =
        SYSTEM_FOLDERS.iter().enumerate().map(|(index, folder)| (PathBuf::from(folder), index == 0)).collect();
    if let Some(home) = home {
        roots.push((home.join("Applications"), false));
    }
    scan_in(&roots)
}

/// The names in a folder, in a fixed order so that the same identifier always comes from the same copy.
fn entries(folder: &Path) -> Vec<(PathBuf, bool)> {
    let Ok(read) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found: Vec<(PathBuf, bool)> = read
        .take(MAX_ENTRIES)
        .filter_map(Result::ok)
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        // A link is not a plain folder, so only a real directory is entered.
        .map(|entry| {
            let plain = entry.file_type().is_ok_and(|kind| kind.is_dir());
            (entry.path(), plain)
        })
        .collect();
    found.sort();
    found
}

fn is_bundle(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "app")
}

fn scan_in(roots: &[(PathBuf, bool)]) -> Vec<InstalledApp> {
    let mut apps = Vec::new();
    // Safari is a link on recent systems, so the real bundle is read.
    let mut add = |path: &Path| apps.extend(fs::canonicalize(path).ok().and_then(|real| read_app(&real)));
    for (root, nested) in roots {
        for (path, plain) in entries(root) {
            if is_bundle(&path) {
                add(&path);
            } else if *nested && plain {
                for (inner, _) in entries(&path) {
                    if is_bundle(&inner) {
                        add(&inner);
                    }
                }
            }
        }
    }
    apps
}

fn read_app(bundle: &Path) -> Option<InstalledApp> {
    if !is_bundle(bundle) {
        return None;
    }
    let info = bundle.join("Contents/Info.plist");
    if fs::metadata(&info).ok()?.len() > MAX_PLIST {
        return None;
    }
    let value = Value::from_file(&info).ok()?;
    parse_info(value.as_dictionary()?, bundle)
}

/// A flag in an `Info.plist` is a boolean, and in some files a string or a number.
fn flag(info: &Dictionary, key: &str) -> bool {
    match info.get(key) {
        Some(Value::Boolean(value)) => *value,
        Some(Value::String(text)) => {
            matches!(text.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes")
        }
        Some(Value::Integer(number)) => number.as_signed().is_some_and(|number| number != 0),
        _ => false,
    }
}

fn text<'a>(info: &'a Dictionary, key: &str) -> Option<&'a str> {
    info.get(key).and_then(Value::as_string)
}

/// An application, or nothing for a bundle that has no identifier or that runs in the background only.
fn parse_info(info: &Dictionary, bundle: &Path) -> Option<InstalledApp> {
    if flag(info, "LSUIElement") || flag(info, "LSBackgroundOnly") {
        return None;
    }
    let names = ["CFBundleDisplayName", "CFBundleName"].into_iter().filter_map(|key| text(info, key));
    Some(InstalledApp {
        id: AppId::new(text(info, "CFBundleIdentifier")?.trim()),
        names: names.chain(bundle.file_stem().and_then(|stem| stem.to_str())).map(str::to_owned).collect(),
        version: text(info, "CFBundleShortVersionString").unwrap_or_default().to_owned(),
        path: bundle.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::testing::scratch;

    fn info(entries: &[(&str, Value)]) -> Dictionary {
        let mut info = Dictionary::new();
        for (key, value) in entries {
            info.insert((*key).to_owned(), value.clone());
        }
        info
    }

    fn string(text: &str) -> Value {
        Value::String(text.to_owned())
    }

    #[test]
    fn the_names_are_the_display_name_then_the_bundle_name_then_the_file() {
        let id = ("CFBundleIdentifier", string(" com.example.app "));
        let of = |entries: &[(&str, Value)]| parse_info(&info(entries), Path::new("/Applications/File.app")).unwrap();
        let both = of(&[id.clone(), ("CFBundleName", string("Name")), ("CFBundleDisplayName", string("Display"))]);
        assert_eq!((both.id.as_str(), both.names), ("com.example.app", vec!["Display".to_owned(), "Name".into(), "File".into()]));
        assert_eq!(of(&[id]).names, ["File"]);
        assert!(parse_info(&Dictionary::new(), Path::new("/File.app")).is_none());
        assert!(parse_info(&info(&[("CFBundleIdentifier", Value::Integer(5.into()))]), Path::new("/File.app")).is_none());
    }

    #[test]
    fn background_and_agent_applications_are_skipped() {
        let id = ("CFBundleIdentifier", string("com.example.app"));
        for flag in ["LSUIElement", "LSBackgroundOnly"] {
            for on in [Value::Boolean(true), string("1"), string("YES"), Value::Integer(1.into())] {
                let hidden = info(&[id.clone(), (flag, on)]);
                assert!(parse_info(&hidden, Path::new("/File.app")).is_none(), "{flag}");
            }
            for off in [Value::Boolean(false), string("0"), Value::Integer(0.into())] {
                let shown = info(&[id.clone(), (flag, off)]);
                assert!(parse_info(&shown, Path::new("/File.app")).is_some(), "{flag}");
            }
        }
    }

    fn write_app(folder: &Path, file: &str, id: &str, name: &str) {
        let contents = folder.join(file).join("Contents");
        fs::create_dir_all(&contents).unwrap();
        let mut dictionary = Dictionary::new();
        dictionary.insert("CFBundleIdentifier".into(), string(id));
        dictionary.insert("CFBundleName".into(), string(name));
        Value::Dictionary(dictionary)
            .to_file_xml(contents.join("Info.plist"))
            .unwrap();
    }

    #[test]
    fn the_scan_follows_links_and_reads_one_plain_folder_level() {
        let base = scratch("apps-scan");
        let applications = base.join("Applications");
        let elsewhere = base.join("elsewhere");
        fs::create_dir_all(&applications).unwrap();
        fs::create_dir_all(&elsewhere).unwrap();
        write_app(&applications, "Zed.app", "com.example.zed", "Zed");
        write_app(&applications, "Alpha.app", "com.example.alpha", "alpha");
        // The same identifier twice: the first folder wins.
        write_app(&applications, "Alpha2.app", "com.example.alpha", "Copy");
        write_app(&elsewhere, "Linked.app", "com.example.linked", "Linked");
        std::os::unix::fs::symlink(elsewhere.join("Linked.app"), applications.join("Link.app")).unwrap();
        // A plain folder is read one level. A bundle folder or a deeper one is not.
        write_app(&applications.join("Suite"), "Tool.app", "com.example.tool", "Tool");
        write_app(&applications.join("Suite/Deep"), "Hidden.app", "com.example.deep", "Deep");
        write_app(&applications.join("Pack.app/Contents/Inner"), "Nested.app", "com.example.nested", "Nested");
        // A link to a folder is not entered.
        std::os::unix::fs::symlink(&elsewhere, applications.join("Shortcut")).unwrap();
        write_app(&applications.join("Not Apps"), "Plain.txt", "com.example.plain", "Plain");
        // A background app, and a bundle with no valid Info.plist.
        let agent = applications.join("Agent.app/Contents");
        fs::create_dir_all(&agent).unwrap();
        fs::write(
            agent.join("Info.plist"),
            r#"<?xml version="1.0"?><plist version="1.0"><dict>
            <key>CFBundleIdentifier</key><string>com.example.agent</string>
            <key>LSUIElement</key><true/></dict></plist>"#,
        )
        .unwrap();
        fs::create_dir_all(applications.join("Broken.app/Contents")).unwrap();
        fs::write(applications.join("Broken.app/Contents/Info.plist"), "not a plist").unwrap();
        // The second folder has the same identifier as the first, and a new one.
        let second = base.join("second");
        write_app(&second, "Alpha Again.app", "com.example.alpha", "Again");
        write_app(&second, "Beta.app", "com.example.beta", "Beta");

        let found = scan_in(&[(applications.clone(), true), (second, false)]);
        let ids: Vec<_> = found.iter().map(|app| app.id.as_str()).collect();
        // The copy that comes first in the folders comes first here: the list keeps that one.
        assert_eq!(
            ids,
            ["com.example.alpha", "com.example.alpha", "com.example.linked", "com.example.tool", "com.example.zed", "com.example.alpha", "com.example.beta"]
        );
        assert_eq!(found[0].names[0], "alpha");
        assert!(found[0].path.ends_with("Alpha.app"));
        assert_eq!(found[2].path, fs::canonicalize(elsewhere.join("Linked.app")).unwrap(), "a link gives the real bundle");
        fs::remove_dir_all(base).unwrap();
    }
}
