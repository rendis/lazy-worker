//! The macOS adapters, one file per intent. A step that moves an intent here replaces its stub
//! and turns on its flag in `capabilities`.

mod applications;
mod clipboard;
mod device_info;
mod discovery;
mod documents;
mod install;
mod jobs;
pub mod local;
mod links;
mod login_item;
mod notifier;
mod power;
mod processes;
mod screen;
mod secrets;
mod settings;
mod ssh_server;
mod terminal;
mod user_session;

use super::{Capabilities, System};

pub fn system() -> System {
    System {
        processes: processes::adapter(),
        jobs: jobs::adapter(),
        user_session: user_session::adapter(),
        terminal: terminal::adapter(),
        applications: applications::adapter(),
        documents: documents::adapter(),
        secrets: secrets::adapter(),
        ssh_server: ssh_server::adapter(),
        screen: screen::adapter(),
        discovery: discovery::adapter(),
        device: device_info::adapter(),
        power: power::adapter(),
        notifier: notifier::adapter(),
        clipboard: clipboard::adapter(),
        login_item: login_item::adapter(),
        settings: settings::adapter(),
        install: install::adapter(),
        links: links::adapter(),
        capabilities: Capabilities { processes: true, links: true, ..Capabilities::none() },
    }
}
