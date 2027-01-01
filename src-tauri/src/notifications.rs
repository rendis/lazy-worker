//! The banners and the sounds of the app: what each one says, and what a click on it opens. `platform::Notifier` shows
//! them. A click removes the entry from the bell, shows the panel, and sends the route to the main window.

use crate::{
    inbox::{self, Entry, Inbox},
    meetings::recorder::{Host, Kind, Offer},
    panel,
    platform::{Answer, Button, Code, Notice, Notifier, Permission, Sound, System},
    preferences::{speaks_spanish, NotificationMode, SoundName},
    Controller,
};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};

/// The event that the main window receives with the route to open.
pub const OPEN_EVENT: &str = "notification-open";
/// The event that tells the main window to read the permission again.
pub const PERMISSION_EVENT: &str = "notification-permission-changed";
/// The question that a detected meeting asks, and the two buttons that answer it.
const PROMPT_ID: &str = "meeting-prompt";
const RECORD_ACTION: &str = "lazyworker.meeting.record";
const DECLINE_ACTION: &str = "lazyworker.meeting.decline";
/// One banner for the latest thing that keeps a recording from hearing, so a repeat replaces the one before.
const WARNING_ID: &str = "meeting-warning";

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

fn notifier(app: &AppHandle) -> Arc<dyn Notifier> {
    app.state::<System>().notifier.clone()
}

/// Listens to the banners and asks for permission. The system asks the person only once.
pub fn install(app: &AppHandle) {
    let handle = app.clone();
    notifier(app).install(Box::new(move |answer| answered(&handle, answer)));
    // The recorder asks the person through banners from here on.
    if let Some(controller) = app.try_state::<Controller>() {
        if let Ok(tools) = controller.lock() {
            tools.meetings.recorder().set_host(Arc::new(MeetingHost(app.clone())));
        }
    }
}

/// What the person did with a banner. The buttons of the meeting question answer it. They show nothing and open nothing.
fn answered(app: &AppHandle, answer: Answer) {
    if answer.id != PROMPT_ID {
        return open(app, Some(&answer.id), &answer.route);
    }
    match answer.button.as_deref() {
        Some(RECORD_ACTION) => answer_prompt(app, true),
        Some(DECLINE_ACTION) => answer_prompt(app, false),
        _ => {
            let _ = panel::show(app);
            let _ = app.emit_to("main", OPEN_EVENT, "meetings");
        }
    }
}

/// Whether the system lets this app show banners, as the webview reads it.
pub fn permission(app: &AppHandle) -> &'static str {
    match notifier(app).permission() {
        Permission::Undecided => "notDetermined",
        Permission::Denied => "denied",
        Permission::Allowed => "authorized",
        Permission::Unknown => "unknown",
    }
}

/// Asks the system for permission again, and tells the main window when the person answers.
pub fn request_permission(app: &AppHandle) {
    let handle = app.clone();
    notifier(app).request(Box::new(move || {
        let _ = handle.emit_to("main", PERMISSION_EVENT, ());
    }));
}

/// Plays a sound of the system.
pub fn play(app: &AppHandle, sound: SoundName) {
    let sound = match sound {
        SoundName::Tink => Sound::Tink,
        SoundName::Pop => Sound::Pop,
        SoundName::Glass => Sound::Glass,
    };
    let notifier = notifier(app);
    let _ = app.run_on_main_thread(move || notifier.play(sound));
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
        "meetingsLockOff" => Some(if spanish {
            ("Reuniones ya se abre sin preguntar".into(), "Siguen cifradas. Haz clic si otras personas usan este dispositivo.".into())
        } else {
            ("Meetings now opens without asking".into(), "They stay encrypted. Click if other people use this device.".into())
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
            let route = entry.route.as_deref().unwrap_or("bell");
            notifier(app).post(&Notice { id: &entry.id, title: &title, body: &body, route, buttons: &[] });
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
fn prompt_text(offer: &Offer, spanish: bool) -> (String, String) {
    let app = offer.app;
    let browser = app.browser;
    let name = app.name;
    if offer.kind == Kind::Separate {
        return if spanish {
            (format!("¿Otra reunión en {name}?"), "Sepárala para guardarla aparte. Si no contestas, sigue en la misma.".into())
        } else {
            (format!("Another meeting in {name}?"), "Separate it to keep it on its own. With no answer it stays in the same one.".into())
        };
    }
    if offer.kind == Kind::Count {
        return if spanish {
            (format!("Reunión detectada en {name}"), "Empieza a grabar en unos segundos.".into())
        } else {
            (format!("Meeting detected in {name}"), "Recording starts in a few seconds.".into())
        };
    }
    match (spanish, browser) {
        (true, false) => (format!("{} está usando el micrófono", app.name), "¿Grabar esta reunión?".into()),
        (true, true) => (format!("{} está usando el micrófono", app.name), format!("¿Grabar esta reunión? Se escuchará todo el audio de {}.", app.name)),
        (false, false) => (format!("{} is using the microphone", app.name), "Record this meeting?".into()),
        (false, true) => (format!("{} is using the microphone", app.name), format!("Record this meeting? All of {}'s audio will be heard.", app.name)),
    }
}

/// A reason that the engine did not write a summary: the service, the plan, the local model.
fn is_summary_code(code: &str) -> bool {
    ["meetingsEngine", "meetingsSummary", "meetingsPlan", "meetingsLocal", "meetingsClaude"].iter().any(|prefix| code.starts_with(prefix))
}

/// The words of a banner about a recording that cannot hear. A code with no words gets the general ones.
fn warning_text(code: &str, spanish: bool) -> (&'static str, &'static str) {
    match (code, spanish) {
        ("meetingsMicrophoneCut", true) => ("Tu micrófono está apagado", "La tapa está cerrada, así que tu voz no entrará en la transcripción."),
        ("meetingsMicrophoneCut", false) => ("Your microphone is off", "The lid is closed, so your voice will not be in the transcript."),
        ("meetingsMicrophoneDenied", true) => ("Falta el permiso del micrófono", "Permite a Lazy Worker usarlo en los ajustes del sistema."),
        ("meetingsMicrophoneDenied", false) => ("Microphone permission is missing", "Allow Lazy Worker to use it in the system settings."),
        ("meetingsMicrophoneUnavailable", true) => ("No se oye el micrófono", "Revisa que haya un micrófono conectado."),
        ("meetingsMicrophoneUnavailable", false) => ("The microphone cannot be heard", "Check that a microphone is connected."),
        ("meetingsAudioSilent", true) => ("No llega el audio de la reunión", "Si la oyes, permite a Lazy Worker grabar el audio del sistema en los ajustes del sistema."),
        ("meetingsAudioSilent", false) => ("The meeting audio is not arriving", "If you can hear it, allow Lazy Worker to record system audio in the system settings."),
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
        ("meetingsScreenNotChosen", true) => ("Ninguna ventana de la llamada elegida", "La reunión se graba, pero sin imágenes ni nombres. Puedes elegir la ventana en Reuniones."),
        ("meetingsScreenNotChosen", false) => ("No window of the call is chosen", "The meeting is recorded, but without pictures or names. You can choose the window in Meetings."),
        ("meetingScreenFailed", true) => ("No se puede leer la ventana de la reunión", "La reunión se graba, pero sin imágenes ni nombres."),
        ("meetingScreenFailed", false) => ("The meeting window cannot be read", "The meeting is recorded, but without pictures or names."),
        ("meetingsClaudeLimit", true) => ("El resumen espera", "Tu plan de Claude llegó a su límite. Se escribe solo cuando vuelva a tener espacio."),
        ("meetingsClaudeLimit", false) => ("The summary waits", "Your Claude plan reached its limit. It is written by itself once the plan has room again."),
        (code, true) if is_summary_code(code) => ("No se pudo escribir el resumen", "Revisa el motor de IA en Ajustes de Reuniones."),
        (code, false) if is_summary_code(code) => ("The summary could not be written", "Check the AI engine in the Meetings settings."),
        (_, true) => ("No se pudo grabar la reunión", "Abre Reuniones para ver qué pasó."),
        (_, false) => ("The meeting could not be recorded", "Open Meetings to see what happened."),
    }
}

/// The question in a banner, when its card cannot open.
fn ask_in_banner(app: &AppHandle, offer: &Offer) {
    let spanish = spanish(app);
    let (title, body) = prompt_text(offer, spanish);
    let (record, decline) = match (offer.kind, spanish) {
        (Kind::Separate, true) => ("Separar", "Es la misma"),
        (Kind::Separate, false) => ("Separate", "It's the same"),
        (Kind::Count, true) => ("Grabar ahora", "Cancelar"),
        (Kind::Count, false) => ("Record now", "Cancel"),
        (Kind::Ask, true) => ("● Grabar", "Ahora no"),
        (Kind::Ask, false) => ("● Record", "Not now"),
    };
    let buttons = [Button { id: RECORD_ACTION, label: record }, Button { id: DECLINE_ACTION, label: decline }];
    notifier(app).post(&Notice { id: PROMPT_ID, title: &title, body: &body, route: "meetings", buttons: &buttons });
}

impl Host for MeetingHost {
    fn ask(&self, offer: &Offer) {
        // Building a window waits for the thread that owns windows, and the engine never waits for a view.
        let (app, offer) = (self.0.clone(), *offer);
        std::thread::spawn(move || {
            if crate::meetings::floating::card::open(&app).is_err() {
                ask_in_banner(&app, &offer);
            }
        });
    }

    fn withdraw(&self) {
        crate::meetings::floating::card::close(&self.0);
        notifier(&self.0).withdraw(PROMPT_ID);
    }

    fn warn(&self, code: Code) {
        let (title, body) = warning_text(code, spanish(&self.0));
        notifier(&self.0).post(&Notice { id: WARNING_ID, title, body, route: "meetings", buttons: &[] });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_banner_says_who_sent_it_and_nothing_of_it() {
        let mut params = std::collections::BTreeMap::new();
        params.insert("device".to_owned(), "Studio".to_owned());
        params.insert("item".to_owned(), "sk-should-never-show".to_owned());
        let entry = Entry { id: "1-2-3".into(), at: 0, kind: inbox::Kind::Message, key: "mailboxSecret".into(), params, route: None, live: false, quiet: false };
        for spanish in [false, true] {
            let (title, body) = banner(&entry, spanish).unwrap();
            assert!(title.contains("Studio"));
            assert!(!title.contains("sk-") && !body.contains("sk-"));
        }
    }
}
