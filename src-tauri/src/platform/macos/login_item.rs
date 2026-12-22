//! The macOS adapter of `LoginItem`: a LaunchAgent of this user that opens the installed app.

use super::installed_identifier;
use crate::platform::{Code, LoginItem};
use serde::Serialize;
use std::{
    fs,
    io::{self, ErrorKind},
    path::PathBuf,
    sync::Arc,
};

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct LaunchAgent<'a> {
    label: &'a str,
    associated_bundle_identifiers: [&'a str; 1],
    program_arguments: [&'a str; 3],
    run_at_load: bool,
}

impl<'a> LaunchAgent<'a> {
    fn new(label: &'a str, bundle_id: &'a str, bundle_path: &'a str) -> Self {
        Self {
            label,
            associated_bundle_identifiers: [bundle_id],
            program_arguments: ["/usr/bin/open", "-a", bundle_path],
            run_at_load: true,
        }
    }
}

pub fn adapter() -> Arc<dyn LoginItem> {
    Arc::new(Agent)
}

struct Agent;

/// The label of the agent and its file. A program that is not in a bundle has none.
fn agent() -> Option<(String, PathBuf)> {
    let label = format!("{}.login", installed_identifier()?);
    let path = PathBuf::from(std::env::var_os("HOME")?).join("Library/LaunchAgents").join(format!("{label}.plist"));
    Some((label, path))
}

impl LoginItem for Agent {
    fn enabled(&self) -> Result<bool, Code> {
        let Some((_, path)) = agent() else { return Ok(false) };
        path.try_exists().map_err(|_| "loginLaunchCheckFailed")
    }

    fn set(&self, on: bool) -> Result<(), Code> {
        let (label, path) = agent().ok_or("loginLaunchRequiresBundle")?;
        if !on {
            return match fs::remove_file(&path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
                Err(_) => Err("loginLaunchSaveFailed"),
            };
        }
        let executable = std::env::current_exe().map_err(|_| "loginLaunchSaveFailed")?;
        let bundle = executable
            .ancestors()
            .nth(3)
            .filter(|bundle| {
                bundle
                    .extension()
                    .is_some_and(|extension| extension == "app")
                    && executable.starts_with(bundle.join("Contents/MacOS"))
            })
            .and_then(|bundle| bundle.to_str())
            .ok_or("loginLaunchRequiresBundle")?;
        let bundle_id = label.trim_end_matches(".login");
        write_agent(&path, &LaunchAgent::new(&label, bundle_id, bundle)).map_err(|_| "loginLaunchSaveFailed")
    }
}

fn write_agent(path: &std::path::Path, agent: &LaunchAgent<'_>) -> io::Result<()> {
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    let mut data = Vec::new();
    plist::to_writer_xml(&mut data, agent).map_err(io::Error::other)?;
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, data)?;
    fs::rename(temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn launch_agent_opens_the_bundle_once_and_escapes_its_path() {
        let bundle = "/Applications/Tools & Utilities/Lazy Worker.app";
        let agent = LaunchAgent::new("test.login", "test", bundle);
        let mut data = Vec::new();
        plist::to_writer_xml(&mut data, &agent).unwrap();
        let decoded: serde_json::Value = plist::from_bytes(&data).unwrap();
        assert_eq!(
            decoded,
            json!({
                "Label": "test.login",
                "AssociatedBundleIdentifiers": ["test"],
                "ProgramArguments": ["/usr/bin/open", "-a", bundle],
                "RunAtLoad": true
            })
        );
    }
}
