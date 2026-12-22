//! The tools that were on, and whether the panel was open, when the app restarted to install an update.
//! The restart stops the tools, and the next launch starts them again and leaves the panel as it was.

use std::{fs, path::Path};

use crate::ToolId;

const FILE: &str = "resume-after-update.json";
/// There while the panel was open. It is a file of its own, because a version that knows only the list still reads that.
const PANEL_FILE: &str = "resume-panel-open";

/// The argument of a launch at login, which the system runs (`login_launch`). The app then opens with its panel closed.
pub const AT_LOGIN: &str = "--at-login";

/// Whether the system opened the app because the person logged in.
pub fn at_login() -> bool {
    std::env::args_os().any(|argument| argument == AT_LOGIN)
}

/// What the last run left for the launch after its update.
#[derive(Debug, PartialEq)]
pub struct Resumed {
    pub tools: Vec<ToolId>,
    pub panel_open: bool,
}

pub fn remember(directory: &Path, tools: &[ToolId], panel_open: bool) {
    let panel = directory.join(PANEL_FILE);
    let _ = if panel_open { fs::write(panel, "") } else { fs::remove_file(panel) };
    if let Ok(contents) = serde_json::to_vec(tools) {
        let _ = fs::write(directory.join(FILE), contents);
    }
}

/// Returns what the last run left, once. `None` means the last exit was not an update.
pub fn take(directory: &Path) -> Option<Resumed> {
    let panel_open = fs::remove_file(directory.join(PANEL_FILE)).is_ok();
    let path = directory.join(FILE);
    let contents = fs::read(&path).ok()?;
    let _ = fs::remove_file(&path);
    serde_json::from_slice(&contents).ok().map(|tools| Resumed { tools, panel_open })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory(name: &str) -> std::path::PathBuf {
        let directory =
            crate::test_support::temp_root().join(format!("lazy-worker-resume-{name}-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        directory
    }

    #[test]
    fn returns_what_it_remembered_once() {
        let directory = directory("once");
        remember(&directory, &[ToolId::Caffeinate, ToolId::Proxy], true);
        assert_eq!(
            take(&directory),
            Some(Resumed { tools: vec![ToolId::Caffeinate, ToolId::Proxy], panel_open: true })
        );
        assert_eq!(take(&directory), None);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn remembers_an_update_with_no_tool_on() {
        let directory = directory("none");
        // An update that did not happen left the panel marked open. The next one, with it closed, says closed.
        remember(&directory, &[], true);
        remember(&directory, &[], false);
        assert_eq!(take(&directory), Some(Resumed { tools: Vec::new(), panel_open: false }));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn drops_a_file_it_cannot_read() {
        let directory = directory("broken");
        fs::write(directory.join(FILE), "not a list").unwrap();
        assert_eq!(take(&directory), None);
        assert!(!directory.join(FILE).exists());
        fs::remove_dir_all(directory).unwrap();
    }
}
