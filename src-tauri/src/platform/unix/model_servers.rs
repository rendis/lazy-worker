//! The Unix adapter of `ModelServers`: Ollama's own program (`ollama serve`, from its app or its command line) and LM
//! Studio's command line (`lms server start` and `stop`, https://lmstudio.ai/docs/cli). Every process goes through
//! `spawn::command`, with no input and no output.

use crate::platform::{Code, ModelServer, ModelServers, StartedServer, SERVER_NOT_INSTALLED};
use std::{
    path::PathBuf,
    process::{Child, Stdio},
    sync::Arc,
};

pub fn adapter() -> Arc<dyn ModelServers> {
    Arc::new(Servers)
}

struct Servers;

/// Where Ollama's app and its installers put its program.
#[cfg(target_os = "macos")]
const OLLAMA: [&str; 3] = ["/Applications/Ollama.app/Contents/Resources/ollama", "/opt/homebrew/bin/ollama", "/usr/local/bin/ollama"];
#[cfg(target_os = "macos")]
const OLLAMA_AT_HOME: &str = "Applications/Ollama.app/Contents/Resources/ollama";
#[cfg(not(target_os = "macos"))]
const OLLAMA: [&str; 2] = ["/usr/local/bin/ollama", "/usr/bin/ollama"];
#[cfg(not(target_os = "macos"))]
const OLLAMA_AT_HOME: &str = ".local/bin/ollama";

fn ollama() -> Option<PathBuf> {
    let at_home = std::env::var_os("HOME").map(|home| PathBuf::from(home).join(OLLAMA_AT_HOME));
    at_home.into_iter().chain(OLLAMA.map(PathBuf::from)).find(|place| place.is_file())
}

/// LM Studio installs its command line in the person's folder.
fn lms() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join(".lmstudio/bin/lms")).filter(|place| place.is_file())
}

fn quiet(program: &PathBuf, args: &[&str]) -> std::process::Command {
    let mut command = crate::spawn::command(program);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command
}

impl ModelServers for Servers {
    fn start(&self, server: ModelServer, port: u16) -> Result<Box<dyn StartedServer>, Code> {
        match server {
            ModelServer::Ollama => {
                let program = ollama().ok_or(SERVER_NOT_INSTALLED)?;
                // `ollama serve` listens where OLLAMA_HOST says (https://docs.ollama.com/faq), so on the person's port.
                let mut command = quiet(&program, &["serve"]);
                command.env("OLLAMA_HOST", format!("127.0.0.1:{port}"));
                let child = command.spawn().map_err(|_| SERVER_NOT_INSTALLED)?;
                Ok(Box::new(OllamaServer(Some(child))))
            }
            ModelServer::LmStudio => {
                let program = lms().ok_or(SERVER_NOT_INSTALLED)?;
                let port = port.to_string();
                let started = quiet(&program, &["server", "start", "--port", &port]).status().map_err(|_| SERVER_NOT_INSTALLED)?;
                if !started.success() {
                    return Err(SERVER_NOT_INSTALLED);
                }
                Ok(Box::new(LmStudioServer(program)))
            }
        }
    }
}

struct OllamaServer(Option<Child>);

impl StartedServer for OllamaServer {
    fn stop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

struct LmStudioServer(PathBuf);

impl StartedServer for LmStudioServer {
    fn stop(&mut self) {
        let _ = quiet(&self.0, &["server", "stop"]).status();
    }
}
