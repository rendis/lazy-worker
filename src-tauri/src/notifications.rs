//! macOS notifications through `UNUserNotificationCenter`, and the notification sound.
//!
//! Tauri's notification plugin does not tell a desktop app which notification was clicked, so the
//! app owns the delegate. Each banner carries the id of its entry in the bell and a route. A click
//! removes the entry from the bell, shows the panel, and sends the route to the main window.

use crate::{
    inbox::{self, Entry, Inbox},
    meetings::{detect::KnownApp, recorder::Host},
    panel, platform::Code,
    preferences::{speaks_spanish, NotificationMode, SoundName},
    Controller,
};
use block2::RcBlock;
use objc2::{
    define_class, msg_send, rc::Retained, runtime::ProtocolObject, AllocAnyThread, DefinedClass,
    MainThreadMarker,
};
use objc2_app_kit::NSSound;
use objc2_foundation::{NSArray, NSDictionary, NSObject, NSObjectProtocol, NSSet, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent, UNNotification,
    UNNotificationAction, UNNotificationActionOptions, UNNotificationCategory, UNNotificationCategoryOptions,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationSettings, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};
use std::{ptr::NonNull, sync::{mpsc, Arc}, time::Duration};
use tauri::{AppHandle, Emitter, Manager};

/// The event that the main window receives with the route to open.
pub const OPEN_EVENT: &str = "notification-open";
/// The event that tells the main window to read the macOS permission again.
pub const PERMISSION_EVENT: &str = "notification-permission-changed";
const ROUTE_KEY: &str = "route";
/// The question that a detected meeting asks, and the two buttons that answer it.
const PROMPT_ID: &str = "meeting-prompt";
const PROMPT_CATEGORY: &str = "lazyworker.meeting.prompt";
const RECORD_ACTION: &str = "lazyworker.meeting.record";
const DECLINE_ACTION: &str = "lazyworker.meeting.decline";
/// One banner for the latest thing that keeps a recording from hearing, so a repeat replaces the one before.
const WARNING_ID: &str = "meeting-warning";

pub struct Ivars {
    app: AppHandle,
}

define_class!(
    // SAFETY: NSObject has no subclassing rules, and the delegate keeps only an AppHandle.
    #[unsafe(super(NSObject))]
    #[name = "LazyWorkerNotificationDelegate"]
    #[ivars = Ivars]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        // A banner that arrives while the app is in front still shows. The app plays its own sound.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            completion: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            completion.call((UNNotificationPresentationOptions::Banner
                | UNNotificationPresentationOptions::List,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            completion: &block2::DynBlock<dyn Fn()>,
        ) {
            let request = response.notification().request();
            let id = request.identifier().to_string();
            // The buttons of the meeting question answer it. They show nothing and open nothing.
            if id == PROMPT_ID {
                match response.actionIdentifier().to_string().as_str() {
                    RECORD_ACTION => answer_prompt(&self.ivars().app, true),
                    DECLINE_ACTION => answer_prompt(&self.ivars().app, false),
                    _ => {
                        let _ = panel::show(&self.ivars().app);
                        let _ = self.ivars().app.emit_to("main", OPEN_EVENT, "meetings");
                    }
                }
                completion.call(());
                return;
            }
            let route = request
                .content()
                .userInfo()
                .objectForKey(&NSString::from_str(ROUTE_KEY))
                .and_then(|value| value.downcast::<NSString>().ok())
                .map(|value| value.to_string());
            open(&self.ivars().app, Some(&id), route.as_deref().unwrap_or("bell"));
            completion.call(());
        }
    }
);

/// Shows the panel at a route. A click on a banner names its entry, which then leaves the bell.
pub fn open(app: &AppHandle, id: Option<&str>, route: &str) {
    if let (Some(id), Some(inbox)) = (id, app.try_state::<Inbox>()) {
        if inbox.dismiss(&[id.to_owned()]).unwrap_or(false) {
            inbox::changed(app);
        }
    }
    let _ = panel::show(app);
    let _ = app.emit_to("main", OPEN_EVENT, route);
}

/// Sets the delegate and asks for permission. macOS asks the person only once.
pub fn install(app: &AppHandle) {
    if MainThreadMarker::new().is_none() {
        return;
    }
    let delegate: Retained<Delegate> = {
        let this = Delegate::alloc().set_ivars(Ivars { app: app.clone() });
        // SAFETY: NSObject's init takes no arguments.
        unsafe { msg_send![super(this), init] }
    };
    // The recorder asks the person through banners from here on.
    if let Some(controller) = app.try_state::<Controller>() {
        if let Ok(tools) = controller.lock() {
            tools.meetings.recorder().set_host(Arc::new(MeetingHost(app.clone())));
        }
    }
    let center = UNUserNotificationCenter::currentNotificationCenter();
    center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    // The center keeps a weak reference, so the delegate lives as long as the app.
    std::mem::forget(delegate);
    // A refusal only leaves the banners off. The bell and the sound still work.
    let answer = RcBlock::new(|_granted: objc2::runtime::Bool, _error: *mut objc2_foundation::NSError| {});
    center.requestAuthorizationWithOptions_completionHandler(
        UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
        &answer,
    );
}

/// Whether macOS lets this app show banners. It waits at most two seconds for the answer.
pub fn permission() -> &'static str {
    let (sender, receiver) = mpsc::channel();
    let answer = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
        // SAFETY: The center passes valid settings for the length of the call.
        let status = unsafe { settings.as_ref() }.authorizationStatus();
        let _ = sender.send(match status {
            UNAuthorizationStatus::NotDetermined => "notDetermined",
            UNAuthorizationStatus::Denied => "denied",
            _ => "authorized",
        });
    });
    UNUserNotificationCenter::currentNotificationCenter()
        .getNotificationSettingsWithCompletionHandler(&answer);
    receiver.recv_timeout(Duration::from_secs(2)).unwrap_or("unknown")
}

/// Asks macOS for permission again, and tells the main window when the person answers.
pub fn request_permission(app: &AppHandle) {
    let app = app.clone();
    let answer = RcBlock::new(move |_granted: objc2::runtime::Bool, _error: *mut objc2_foundation::NSError| {
        let _ = app.emit_to("main", PERMISSION_EVENT, ());
    });
    UNUserNotificationCenter::currentNotificationCenter().requestAuthorizationWithOptions_completionHandler(
        UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
        &answer,
    );
}

/// The address of the Notifications pane at one app. It holds the bundle identifier and nothing else.
fn settings_url(identifier: &str) -> Option<String> {
    let valid = !identifier.is_empty()
        && identifier.len() <= 255
        && identifier
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'));
    valid.then(|| format!("x-apple.systempreferences:com.apple.preference.notifications?id={identifier}"))
}

/// Opens the Notifications pane of System Settings at this app.
pub fn open_settings(identifier: &str) -> Result<(), &'static str> {
    let url = settings_url(identifier).ok_or("notificationSettingsFailed")?;
    let opened = crate::spawn::command("/usr/bin/open")
        .arg(url)
        .stdin(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if opened {
        Ok(())
    } else {
        Err("notificationSettingsFailed")
    }
}

/// Shows a banner. A click opens `route` in the panel and removes the entry `id` from the bell.
fn post(id: &str, title: &str, body: &str, route: &str) {
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(title));
    content.setBody(&NSString::from_str(body));
    let key = NSString::from_str(ROUTE_KEY);
    let value = NSString::from_str(route);
    let info: Retained<NSDictionary<NSString, NSString>> =
        NSDictionary::from_slices(&[&*key], &[&*value]);
    // SAFETY: The dictionary holds only strings, which a notification can store, and erasing its
    // key and value types keeps the same object.
    unsafe { content.setUserInfo(&Retained::cast_unchecked::<NSDictionary>(info)) };
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &NSString::from_str(id),
        &content,
        None,
    );
    UNUserNotificationCenter::currentNotificationCenter()
        .addNotificationRequest_withCompletionHandler(&request, None);
}

/// Plays a system sound on the main thread.
pub fn play(app: &AppHandle, sound: SoundName) {
    let _ = app.run_on_main_thread(move || {
        if let Some(sound) = NSSound::soundNamed(&NSString::from_str(sound.system_name())) {
            sound.play();
        }
    });
}

/// The banner of an entry, in the language of the app. An entry with no banner text gets none.
fn banner(entry: &Entry, spanish: bool) -> Option<(String, String)> {
    let param = |name: &str| entry.params.get(name).map(String::as_str).unwrap_or_default();
    match entry.key.as_str() {
        "notifyUpdate" => Some(if spanish {
            (format!("La versión {} está lista", param("version")), "Reinicia para actualizar".into())
        } else {
            (format!("Version {} is ready", param("version")), "Restart to update".into())
        }),
        "notifyAutoUpdate" => Some(if spanish {
            ("Lazy Worker se actualiza en 1 min".into(), "Se reinicia la app, no el dispositivo.".into())
        } else {
            ("Lazy Worker updates in 1 min".into(), "The app restarts, not the device.".into())
        }),
        // The device name and the text came from another device. A banner shows them as plain text.
        "mailboxText" => Some((param("device").to_owned(), param("item").to_owned())),
        // A secret never shows what it holds: only who sent it.
        "mailboxSecret" => Some(if spanish {
            (format!("{} te envió un secreto", param("device")), "Abre el buzón para copiarlo. Caduca en 10 minutos.".into())
        } else {
            (format!("{} sent you a secret", param("device")), "Open the mailbox to copy it. It expires in 10 minutes.".into())
        }),
        "mailboxFile" => Some(if spanish {
            (format!("{} te envió un archivo", param("device")), param("item").to_owned())
        } else {
            (format!("{} sent you a file", param("device")), param("item").to_owned())
        }),
        "proxyAppReopened" => Some(if spanish {
            (
                format!("{} se reabrió desde Lazy Worker", param("name")),
                format!("Se abrió por fuera y se reconectó por {}. Haz clic para ajustar.", param("device")),
            )
        } else {
            (
                format!("{} reopened via Lazy Worker", param("name")),
                format!("Opened outside Lazy Worker and reconnected via {}. Click to adjust.", param("device")),
            )
        }),
        "proxyAppReopenFailed" => Some(if spanish {
            (
                format!("No se pudo reabrir {}", param("name")),
                "Se cerró al detectarla por fuera, pero falló al reabrir con esta conexión.".into(),
            )
        } else {
            (
                format!("Could not reopen {}", param("name")),
                "Closed after launching outside, but reopening with this connection failed.".into(),
            )
        }),
        "proxyAppOutside" => Some(if spanish {
            (
                format!("{} sigue abierta por fuera de Lazy Worker", param("name")),
                if param("detail") == "reopenQuitTimeout" { "No se cerró. Puede que te esté preguntando algo." } else { "Sigue abierta sin su conexión." }.into(),
            )
        } else {
            (
                format!("{} still runs outside Lazy Worker", param("name")),
                if param("detail") == "reopenQuitTimeout" { "It did not close. It may be asking you something." } else { "It stays open without its connection." }.into(),
            )
        }),
        _ => None,
    }
}

/// Sounds and shows a banner for a new entry, as the preferences allow.
pub fn alert(app: &AppHandle, entry: &Entry) {
    let Some(preferences) = app
        .try_state::<Controller>()
        .and_then(|controller| controller.lock().ok().map(|tools| tools.activity.preferences()))
    else {
        return;
    };
    let settings = preferences.notifications;
    if settings.mode == NotificationMode::Off {
        return;
    }
    if settings.sound {
        play(app, settings.sound_name);
    }
    if settings.mode == NotificationMode::System {
        if let Some((title, body)) = banner(entry, speaks_spanish(preferences.language)) {
            post(&entry.id, &title, &body, entry.route.as_deref().unwrap_or("bell"));
        }
    }
}

/// The person answered the question of a detected meeting from its banner.
fn answer_prompt(app: &AppHandle, record: bool) {
    let recorder = app.try_state::<Controller>().and_then(|controller| controller.lock().ok().map(|tools| tools.meetings.recorder()));
    if let Some(recorder) = recorder {
        recorder.answer(record);
    }
}

fn spanish(app: &AppHandle) -> bool {
    app.try_state::<Controller>()
        .and_then(|controller| controller.lock().ok().map(|tools| speaks_spanish(tools.activity.preferences().language)))
        .unwrap_or(false)
}

/// What the recorder needs of the app: a banner with two buttons for the question, banners for what stops the
/// recording from hearing, and a fresh menu bar. None of them shows anything that was said in a meeting.
pub struct MeetingHost(pub AppHandle);

/// The words of the question for a program: title and body.
fn prompt_text(app: &KnownApp, spanish: bool) -> (String, String) {
    let browser = app.browser;
    match (spanish, browser) {
        (true, false) => (format!("{} está usando el micrófono", app.name), "¿Grabar esta reunión?".into()),
        (true, true) => (format!("{} está usando el micrófono", app.name), format!("¿Grabar esta reunión? Se escuchará todo el audio de {}.", app.name)),
        (false, false) => (format!("{} is using the microphone", app.name), "Record this meeting?".into()),
        (false, true) => (format!("{} is using the microphone", app.name), format!("Record this meeting? All of {}'s audio will be heard.", app.name)),
    }
}

/// A reason that the engine did not write a summary: the service, the plan, the local model.
fn is_summary_code(code: &str) -> bool {
    ["meetingsEngine", "meetingsSummary", "meetingsPlan", "meetingsLocal"].iter().any(|prefix| code.starts_with(prefix))
}

/// The words of a banner about a recording that cannot hear. A code with no words gets the general ones.
fn warning_text(code: &str, spanish: bool) -> (&'static str, &'static str) {
    match (code, spanish) {
        ("meetingsMicrophoneCut", true) => ("Tu micrófono está apagado", "La tapa está cerrada, así que tu voz no entrará en la transcripción."),
        ("meetingsMicrophoneCut", false) => ("Your microphone is off", "The lid is closed, so your voice will not be in the transcript."),
        ("meetingsMicrophoneDenied", true) => ("Falta el permiso del micrófono", "Permite a Lazy Worker usarlo en Ajustes del Sistema."),
        ("meetingsMicrophoneDenied", false) => ("Microphone permission is missing", "Allow Lazy Worker to use it in System Settings."),
        ("meetingsMicrophoneUnavailable", true) => ("No se oye el micrófono", "Revisa que haya un micrófono conectado."),
        ("meetingsMicrophoneUnavailable", false) => ("The microphone cannot be heard", "Check that a microphone is connected."),
        ("meetingsAudioSilent", true) => ("No llega el audio de la reunión", "Si la oyes, permite a Lazy Worker grabar el audio del sistema en Ajustes del Sistema."),
        ("meetingsAudioSilent", false) => ("The meeting audio is not arriving", "If you can hear it, allow Lazy Worker to record system audio in System Settings."),
        ("meetingsEchoFailed", true) => ("El eco no se está quitando", "La reunión también puede aparecer como palabras tuyas. Con audífonos se evita."),
        ("meetingsEchoFailed", false) => ("Echo is not being removed", "The meeting may also appear as your own words. Headphones avoid it."),
        ("meetingAudioFailed", true) => ("No se oye la reunión", "Lazy Worker no pudo escuchar el audio de la reunión."),
        ("meetingAudioFailed", false) => ("The meeting cannot be heard", "Lazy Worker could not listen to the meeting audio."),
        ("meetingsModelsMissing", true) => ("Faltan modelos", "Descarga los modelos de voz y transcripción en Reuniones antes de grabar."),
        ("meetingsModelsMissing", false) => ("Models are missing", "Download the voice and transcription models in Meetings before recording."),
        ("meetingIncomplete", true) => ("Transcripción parcial", "Parte del audio no se pudo transcribir. Revisa los tramos afectados en Reuniones."),
        ("meetingIncomplete", false) => ("Partial transcript", "Some audio could not be transcribed. Review the affected times in Meetings."),
        ("meetingsImproveDiskFull", true) => ("No se pudo mejorar la transcripción", "El disco está lleno. La reunión queda con el texto en vivo."),
        ("meetingsImproveDiskFull", false) => ("Couldn't improve the transcript", "The disk is full. The meeting keeps its live text."),
        ("meetingRecordingBusy", true) => ("Captura en curso", "Termina la otra grabación o el registro de tu voz antes de grabar."),
        ("meetingRecordingBusy", false) => ("Capture in progress", "Finish the other recording or voice enrollment before recording."),
        ("meetingsModelCorrupt" | "meetingsModelLoadFailed" | "meetingsTranscribeFailed" | "meetingsHelperUnsafe", true) => ("No se puede transcribir", "Abre Reuniones para revisar los modelos de voz y transcripción."),
        ("meetingsModelCorrupt" | "meetingsModelLoadFailed" | "meetingsTranscribeFailed" | "meetingsHelperUnsafe", false) => ("The meeting cannot be transcribed", "Open Meetings to check the voice and transcription models."),
        ("meetingsScreenDenied", true) => ("Falta el permiso de grabación de pantalla", "Permite a Lazy Worker leer la ventana de la reunión en Ajustes del Sistema. La reunión se graba, pero sin imágenes ni nombres."),
        ("meetingsScreenDenied", false) => ("Screen Recording permission is missing", "Allow Lazy Worker to read the meeting window in System Settings. The meeting is recorded, but without pictures or names."),
        ("meetingScreenFailed", true) => ("No se puede leer la ventana de la reunión", "La reunión se graba, pero sin imágenes ni nombres."),
        ("meetingScreenFailed", false) => ("The meeting window cannot be read", "The meeting is recorded, but without pictures or names."),
        (code, true) if is_summary_code(code) => ("No se pudo escribir el resumen", "Revisa el motor de IA en Ajustes de Reuniones."),
        (code, false) if is_summary_code(code) => ("The summary could not be written", "Check the AI engine in the Meetings settings."),
        (_, true) => ("No se pudo grabar la reunión", "Abre Reuniones para ver qué pasó."),
        (_, false) => ("The meeting could not be recorded", "Open Meetings to see what happened."),
    }
}

impl Host for MeetingHost {
    fn ask(&self, app: &KnownApp) {
        let spanish = spanish(&self.0);
        let (title, body) = prompt_text(app, spanish);
        let (record, decline) = if spanish { ("● Grabar", "Ahora no") } else { ("● Record", "Not now") };
        post_prompt(&title, &body, record, decline);
    }

    fn withdraw(&self) {
        let ids = NSArray::from_retained_slice(&[NSString::from_str(PROMPT_ID)]);
        let center = UNUserNotificationCenter::currentNotificationCenter();
        center.removeDeliveredNotificationsWithIdentifiers(&ids);
        center.removePendingNotificationRequestsWithIdentifiers(&ids);
    }

    fn warn(&self, code: Code) {
        let (title, body) = warning_text(code, spanish(&self.0));
        post(WARNING_ID, title, body, "meetings");
    }

    fn changed(&self) {
        crate::tray::refresh(&self.0);
        // The floating window opens with a recording and stays a while after it.
        crate::meetings::floating::sync(&self.0);
    }

    fn level(&self, level: crate::meetings::recorder::Level) {
        // Two numbers for the waveforms of the panel and the floating window; never audio.
        let _ = self.0.emit_to("main", "meeting-level", level);
        let _ = self.0.emit_to(crate::meetings::floating::LABEL, "meeting-level", level);
    }
}

/// Shows the question with its two buttons. The category names the buttons in the language of the app, so it is set
/// again each time.
fn post_prompt(title: &str, body: &str, record: &str, decline: &str) {
    let action = |id: &str, label: &str| UNNotificationAction::actionWithIdentifier_title_options(&NSString::from_str(id), &NSString::from_str(label), UNNotificationActionOptions::empty());
    let actions = NSArray::from_retained_slice(&[action(RECORD_ACTION, record), action(DECLINE_ACTION, decline)]);
    let category = UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
        &NSString::from_str(PROMPT_CATEGORY),
        &actions,
        &NSArray::new(),
        UNNotificationCategoryOptions::empty(),
    );
    let center = UNUserNotificationCenter::currentNotificationCenter();
    center.setNotificationCategories(&NSSet::from_retained_slice(&[category]));
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(title));
    content.setBody(&NSString::from_str(body));
    content.setCategoryIdentifier(&NSString::from_str(PROMPT_CATEGORY));
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&NSString::from_str(PROMPT_ID), &content, None);
    center.addNotificationRequest_withCompletionHandler(&request, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_banner_says_who_sent_it_and_nothing_of_it() {
        let mut params = std::collections::BTreeMap::new();
        params.insert("device".to_owned(), "Studio".to_owned());
        params.insert("item".to_owned(), "sk-should-never-show".to_owned());
        let entry = Entry { id: "1-2-3".into(), at: 0, kind: inbox::Kind::Message, key: "mailboxSecret".into(), params, route: None, live: false };
        for spanish in [false, true] {
            let (title, body) = banner(&entry, spanish).unwrap();
            assert!(title.contains("Studio"));
            assert!(!title.contains("sk-") && !body.contains("sk-"));
        }
    }

    #[test]
    fn the_settings_address_holds_only_a_bundle_identifier() {
        assert_eq!(
            settings_url("com.rendis.lazyworker").as_deref(),
            Some("x-apple.systempreferences:com.apple.preference.notifications?id=com.rendis.lazyworker")
        );
        assert!(settings_url("").is_none());
        assert!(settings_url("com.x&y=1").is_none());
        assert!(settings_url("com x").is_none());
    }
}
