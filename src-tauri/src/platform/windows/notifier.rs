//! The Windows adapter of `Notifier`: toasts of an app that is not a package.
//!
//! Windows shows a toast only for an application id it knows. The app writes its id with its name and its icon for this
//! user, so toasts work from the installed app and from a copy that no installer placed.

use super::registry;
use crate::platform::{Answer, Notice, Notifier, OnAnswer, Permission, Sound};
use std::{
    collections::VecDeque,
    fs,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
};
use windows::{
    core::{IInspectable, Interface, HSTRING},
    Data::Xml::Dom::XmlDocument,
    Foundation::TypedEventHandler,
    UI::Notifications::{NotificationSetting, ToastActivatedEventArgs, ToastNotification, ToastNotificationManager, ToastNotifier},
};
use windows_sys::Win32::{
    Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT},
    UI::Shell::SetCurrentProcessExplicitAppUserModelID,
};

/// The toasts that are kept to hear their clicks. Older ones still open the app through Windows, but say nothing.
const KEPT: usize = 32;
/// The group of every toast of the app, which `withdraw` needs beside the tag.
const GROUP: &str = "lazy-worker";
const ICON: &[u8] = include_bytes!("../../../icons/icon.png");

pub fn adapter() -> Arc<dyn Notifier> {
    Arc::new(Toasts::default())
}

#[derive(Default)]
struct Toasts {
    on_answer: OnceLock<Arc<OnAnswer>>,
    shown: Mutex<VecDeque<(String, ToastNotification)>>,
}

/// The key of this user that holds the id of the app for its toasts. The uninstaller deletes it.
fn app_key() -> String {
    format!(r"Software\Classes\AppUserModelId\{}", super::IDENTIFIER)
}

/// The picture of the app beside its toasts. It must be a file, so the app writes the one it carries.
fn icon_file() -> Option<PathBuf> {
    let folder = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(super::IDENTIFIER);
    let file = folder.join("notification.png");
    if fs::metadata(&file).is_ok_and(|meta| meta.len() == ICON.len() as u64) {
        return Some(file);
    }
    fs::create_dir_all(&folder).ok()?;
    fs::write(&file, ICON).ok()?;
    Some(file)
}

fn notifier() -> windows::core::Result<ToastNotifier> {
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(super::IDENTIFIER))
}

/// Text inside the XML of a toast. XML has no way to write a control character, so they go.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\n' | '\t' => out.push(' '),
            character if character.is_control() || matches!(character, '\u{fffe}' | '\u{ffff}') => {}
            character => out.push(character),
        }
    }
    out
}

/// The toast as Windows reads it. It makes no sound, because the app plays the one the person chose.
fn toast_xml(notice: &Notice) -> String {
    let actions: String = notice
        .buttons
        .iter()
        .map(|button| format!(r#"<action content="{}" arguments="{}"/>"#, escaped(button.label), escaped(button.id)))
        .collect();
    format!(
        r#"<toast launch=""><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual><actions>{actions}</actions><audio silent="true"/></toast>"#,
        escaped(notice.title),
        escaped(notice.body)
    )
}

impl Toasts {
    fn show(&self, notice: &Notice) -> windows::core::Result<()> {
        let document = XmlDocument::new()?;
        document.LoadXml(&HSTRING::from(toast_xml(notice)))?;
        let toast = ToastNotification::CreateToastNotification(&document)?;
        toast.SetTag(&HSTRING::from(notice.id))?;
        toast.SetGroup(&HSTRING::from(GROUP))?;
        if let Some(on_answer) = self.on_answer.get().cloned() {
            let (id, route) = (notice.id.to_owned(), notice.route.to_owned());
            toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, arguments| {
                let pressed = arguments
                    .as_ref()
                    .and_then(|arguments| arguments.cast::<ToastActivatedEventArgs>().ok())
                    .and_then(|arguments| arguments.Arguments().ok())
                    .map(|text| text.to_string())
                    .filter(|text| !text.is_empty());
                on_answer(Answer { id: id.clone(), route: route.clone(), button: pressed });
                Ok(())
            }))?;
        }
        notifier()?.Show(&toast)?;
        if let Ok(mut shown) = self.shown.lock() {
            shown.retain(|(id, _)| id != notice.id);
            shown.push_back((notice.id.to_owned(), toast));
            while shown.len() > KEPT {
                shown.pop_front();
            }
        }
        Ok(())
    }
}

impl Notifier for Toasts {
    fn install(&self, on_answer: OnAnswer) {
        let _ = self.on_answer.set(Arc::new(on_answer));
        let key = app_key();
        let _ = registry::write_text(&key, "DisplayName", "Lazy Worker");
        if let Some(icon) = icon_file().as_ref().and_then(|file| file.to_str()) {
            let _ = registry::write_text(&key, "IconUri", icon);
        }
        let id: Vec<u16> = super::IDENTIFIER.encode_utf16().chain([0]).collect();
        // SAFETY: the id ends with a zero and lives for the whole call.
        unsafe { SetCurrentProcessExplicitAppUserModelID(id.as_ptr()) };
    }

    /// Windows asks nothing: toasts are on until the person turns them off.
    fn permission(&self) -> Permission {
        match notifier().and_then(|notifier| notifier.Setting()) {
            Ok(NotificationSetting::Enabled) => Permission::Allowed,
            Ok(_) => Permission::Denied,
            // An app that never showed one is not on the list of Windows yet.
            Err(_) => Permission::Unknown,
        }
    }

    fn request(&self, answered: Box<dyn Fn() + Send>) {
        answered();
    }

    fn post(&self, notice: &Notice) {
        if let Err(error) = self.show(notice) {
            eprintln!("Could not show a notification: {error}");
        }
    }

    fn withdraw(&self, id: &str) {
        if let Ok(mut shown) = self.shown.lock() {
            shown.retain(|(other, _)| other != id);
        }
        let _ = ToastNotificationManager::History()
            .and_then(|history| history.RemoveGroupedTagWithId(&HSTRING::from(id), &HSTRING::from(GROUP), &HSTRING::from(super::IDENTIFIER)));
    }

    /// The sound scheme of the person decides what each one plays.
    fn play(&self, sound: Sound) {
        let alias = match sound {
            Sound::Tink => "SystemAsterisk",
            Sound::Pop => "Notification.Default",
            Sound::Glass => "MailBeep",
        };
        let alias: Vec<u16> = alias.encode_utf16().chain([0]).collect();
        // SAFETY: the alias ends with a zero, and Windows copies it before the call returns.
        unsafe { PlaySoundW(alias.as_ptr(), std::ptr::null_mut(), SND_ALIAS | SND_ASYNC | SND_NODEFAULT) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Button;

    #[test]
    fn text_from_another_device_stays_text() {
        let hostile = r#"</text><action content="x"/> & 'q' "z""#;
        let xml = toast_xml(&Notice { id: "1", title: hostile, body: "a\u{0}b\nc", route: "bell", buttons: &[Button { id: "yes", label: "S\u{ed}" }] });
        assert_eq!(xml.matches("<action ").count(), 1);
        assert!(xml.contains("<text>ab c</text>") && xml.contains(r#"arguments="yes""#), "{xml}");
        let document = XmlDocument::new().unwrap();
        document.LoadXml(&HSTRING::from(xml)).unwrap();
        let texts = document.GetElementsByTagName(&HSTRING::from("text")).unwrap();
        assert_eq!(texts.Item(0).unwrap().InnerText().unwrap().to_string(), hostile);
    }
}
