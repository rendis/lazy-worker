//! Test fakes, one per intent. Domain tests take `system()` and replace the field they check:
//! `System { terminal: terminal.clone(), ..fake::system() }`, with `terminal` an `Arc` of the fake
//! they read back. Recording fakes keep each call they got, in order.

mod applications;
mod clipboard;
mod device_info;
mod discovery;
mod documents;
mod global_shortcut;
mod jobs;
mod launcher_window;
mod link_priority;
mod login_item;
mod web_page;
mod crash_reports;
mod meeting_audio;
mod meeting_screen;
mod meeting_window;
mod meetings;
mod notifier;
mod power;
mod presence;
mod processes;
mod screen;
mod screen_cover;
mod secrets;
mod session_activity;
mod app_mirror;
mod settings;
mod shell_host;
mod ssh_server;
mod terminal;
mod language_model;
mod model_servers;
mod speakers;
mod transcriber;
mod user_session;
mod verification;
mod whiteboard_host;

pub use applications::Applications;
pub use clipboard::Clipboard;
pub use device_info::DeviceInfo;
pub use discovery::Discovery;
pub use documents::{Document, Documents};
pub use global_shortcut::FakeGlobalShortcut;
pub use jobs::Jobs;
pub use launcher_window::LauncherWindow;
pub use link_priority::LinkPriority;
pub use login_item::LoginItem;
pub use web_page::WebPage;
pub use crash_reports::CrashReports;
pub use meeting_audio::{wav, wav_samples, MeetingAudio};
pub use meeting_screen::MeetingScreen;
pub use meeting_window::FloatingWindow;
pub use meetings::MeetingSupport;
pub use notifier::{Notifier, Posted};
pub use power::Power;
pub use presence::Presence;
pub use processes::Processes;
pub use screen::ScreenSharing;
pub use screen_cover::ScreenCover;
pub use secrets::Secrets;
pub use session_activity::SessionActivity;
pub use app_mirror::{AppMirror, TERMINAL};
pub use settings::SystemSettings;
pub use shell_host::ShellHost;
pub use ssh_server::SshServer;
pub use terminal::Terminal;
pub use language_model::LanguageModel;
pub use model_servers::ModelServers;
pub use speakers::Speakers;
pub use transcriber::Transcriber;
pub use verification::Verification;
pub use user_session::UserSession;
pub use whiteboard_host::WhiteboardHostFake;

use super::{Capabilities, System};
use std::sync::{Arc, Mutex};

/// A system of fakes that can do everything and touches nothing of the machine.
pub fn system() -> System {
    System {
        processes: Arc::new(Processes::default()),
        jobs: Arc::new(Jobs::default()),
        user_session: Arc::new(UserSession::default()),
        terminal: Arc::new(Terminal::default()),
        applications: Arc::new(Applications::default()),
        documents: Arc::new(Documents::default()),
        secrets: Arc::new(Secrets::default()),
        ssh_server: Arc::new(SshServer::default()),
        shell_host: Arc::new(ShellHost::default()),
        screen: Arc::new(ScreenSharing::default()),
        discovery: Arc::new(Discovery::default()),
        device: Arc::new(DeviceInfo::default()),
        power: Arc::new(Power::default()),
        presence: Arc::new(Presence::default()),
        notifier: Arc::new(Notifier::default()),
        clipboard: Arc::new(Clipboard::default()),
        login_item: Arc::new(LoginItem::default()),
        web_page: Arc::new(WebPage::default()),
        crash_reports: Arc::new(CrashReports::default()),
        settings: Arc::new(SystemSettings::default()),
        app_mirror: Arc::new(AppMirror::default()),
        link_priority: Arc::new(LinkPriority::default()),
        meeting_support: Arc::new(MeetingSupport::default()),
        meeting_audio: Arc::new(MeetingAudio::default()),
        meeting_screen: Arc::new(MeetingScreen::default()),
        floating_window: Arc::new(FloatingWindow::default()),
        launcher_window: Arc::new(LauncherWindow::default()),
        global_shortcut: Arc::new(FakeGlobalShortcut::default()),
        screen_cover: Arc::new(ScreenCover::default()),
        transcriber: Arc::new(Transcriber::default()),
        speakers: Arc::new(Speakers::default()),
        language_model: Arc::new(LanguageModel::default()),
        model_servers: Arc::new(ModelServers::default()),
        verification: Arc::new(Verification::default()),
        session_activity: Arc::new(SessionActivity::default()),
        install: super::unsupported::install(),
        whiteboard_host: Arc::new(WhiteboardHostFake::default()),
        capabilities: Capabilities {
            processes: true,
            jobs: true,
            terminal: true,
            applications: true,
            remote_files: true,
            secrets: true,
            controlled: true,
            remote_login: true,
            screen_sharing: true,
            device_windows: true,
            link_priority: true,
            discovery: true,
            keep_awake: true,
            lid_sleep: true,
            notifications: true,
            clipboard: true,
            login_item: true,
            settings: true,
            meetings: true,
            whiteboard: true,
            launcher: true,
            buttons_over_page: true,
            glass: true,
            capture_signal: true,
            handwriting: true,
        },
    }
}

/// The calls a recording fake got, in order.
#[derive(Debug)]
pub struct Calls<T>(Mutex<Vec<T>>);

impl<T> Default for Calls<T> {
    fn default() -> Self {
        Self(Mutex::new(Vec::new()))
    }
}

impl<T: Clone> Calls<T> {
    pub fn push(&self, call: T) {
        self.0.lock().unwrap().push(call);
    }

    pub fn all(&self) -> Vec<T> {
        self.0.lock().unwrap().clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{self, Pane, Run, SecretName};

    #[test]
    fn a_test_replaces_one_field_and_reads_its_calls_back() {
        let terminal = Arc::new(Terminal::default());
        let system = System { terminal: terminal.clone(), ..system() };
        let run = Run {
            program: "client".into(),
            args: vec!["--flag".into()],
            env: vec![("HOME".into(), "/home".into())],
            cwd: None,
            io: platform::Io::Inherit,
        };
        system.terminal.open("Client", &run, platform::Setup::Person).unwrap();
        assert_eq!(terminal.opened.all(), vec![("Client".to_owned(), run, platform::Setup::Person)]);
    }

    #[test]
    fn secrets_round_trip_in_memory() {
        let secrets = system().secrets;
        let name = SecretName { service: "service", account: "account" };
        assert_eq!(secrets.has(name), Ok(false));
        secrets.set(name, b"value").unwrap();
        assert_eq!(secrets.get(name).unwrap().as_deref().map(Vec::as_slice), Some(&b"value"[..]));
        secrets.delete(name).unwrap();
        secrets.delete(name).unwrap();
        assert_eq!(secrets.get(name), Ok(None));
    }

    #[test]
    fn recording_fakes_keep_their_calls() {
        let clipboard = Arc::new(Clipboard::default());
        let settings = Arc::new(SystemSettings::default());
        let system = System { clipboard: clipboard.clone(), settings: settings.clone(), ..system() };
        system.clipboard.write("one", false).unwrap();
        system.clipboard.write("two", true).unwrap();
        system.settings.open(Pane::Notifications).unwrap();
        assert_eq!(clipboard.written.all(), vec![("one".to_owned(), false), ("two".to_owned(), true)]);
        assert_eq!(settings.opened.all(), vec![Pane::Notifications]);
        assert!(system.capabilities.clipboard);
    }

    #[test]
    fn documents_and_banners_are_recorded() {
        let documents = Arc::new(Documents::default());
        let notifier = Arc::new(Notifier::default());
        let system = System { documents: documents.clone(), notifier: notifier.clone(), ..system() };
        system.documents.reveal("/file".as_ref()).unwrap();
        system.notifier.post(&platform::Notice { id: "1", title: "Title", body: "Body", route: "tools", buttons: &[] });
        assert_eq!(documents.calls.all(), vec![Document::Reveal("/file".into())]);
        assert_eq!(
            notifier.posted.all(),
            vec![Posted { id: "1".into(), title: "Title".into(), body: "Body".into(), route: "tools".into(), buttons: Vec::new() }]
        );
    }
}
