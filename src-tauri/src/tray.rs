use crate::{panel, preferences::speaks_spanish, Controller, ToolId};
use crate::platform::tray_icon::{self, Badges};
use std::{io, sync::Mutex};
use tauri::{
    async_runtime,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    App, AppHandle, Emitter, Manager,
};

const TRAY_ID: &str = "lazy-worker";
const CONTROLLED: &str = "tray-controlled";
const NOTIFICATIONS: &str = "tray-notifications";
const OPEN: &str = "tray-open";
const LAUNCHER: &str = "tray-launcher";
const START_SELECTED: &str = "tray-start-selected";
const STOP_SELECTED: &str = "tray-stop-selected";
const ACTIVITY: &str = "tray-activity";
const CAFFEINATE: &str = "tray-caffeinate";
const PROXY: &str = "tray-proxy";
const MEETINGS: &str = "tray-meetings";
const RECORD: &str = "tray-record";
const SHOW_WINDOW: &str = "tray-meeting-window";
const WB_SCREEN: &str = "tray-wb-screen";
const WB_BOARD: &str = "tray-wb-board";
const QUIT: &str = "tray-quit";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct ToolState {
    supported: bool,
    active: bool,
    failed: bool,
    /// Minutes until a running tool turns itself off, rounded up. Only a tool with a timer has them.
    minutes_left: Option<u64>,
}

/// "47 min" or "1 h 5 min", with the words that say what is left.
fn time_left(minutes: u64, spanish: bool) -> String {
    let span = if minutes >= 60 {
        match minutes % 60 {
            0 => format!("{} h", minutes / 60),
            rest => format!("{} h {rest} min", minutes / 60),
        }
    } else {
        format!("{minutes} min")
    };
    if spanish { format!("faltan {span}") } else { format!("{span} left") }
}

#[derive(Clone, Default, PartialEq, Eq)]
struct MenuState {
    spanish: bool,
    /// The names of the devices that have an open connection to control this one.
    controlled_by: Vec<String>,
    /// The notifications that the bell shows. Each one is still new.
    unread: usize,
    can_start_selected: bool,
    can_stop_selected: bool,
    update_available: bool,
    activity: ToolState,
    caffeinate: ToolState,
    proxy: ToolState,
    meetings: ToolState,
    /// A meeting is being recorded. It shows as a running tool, even while detection is off.
    recording: bool,
    /// The person hid the floating window of the recording: the menu offers to show it.
    window_hidden: bool,
    /// The colors that the bar behind the icon asks for.
    bar: tray_icon::Bar,
}

impl MenuState {
    fn read(app: &AppHandle) -> Option<Self> {
        let controller = app.state::<Controller>();
        let mut tools = controller.try_lock().ok()?;
        let preferences = tools.activity.preferences();
        let statuses = tools.statuses();
        let activity = ToolState {
            supported: statuses.activity.supported,
            active: statuses.activity.mode != "off",
            failed: statuses.activity.error.is_some(),
            minutes_left: statuses.activity.seconds_left.filter(|_| statuses.activity.mode != "off").map(|seconds| seconds.div_ceil(60)),
        };
        let caffeinate = ToolState {
            supported: statuses.caffeinate.supported,
            active: statuses.caffeinate.mode != "off",
            failed: statuses.caffeinate.error.is_some(),
            minutes_left: statuses.caffeinate.seconds_left.filter(|_| statuses.caffeinate.mode != "off").map(|seconds| seconds.div_ceil(60)),
        };
        let proxy = ToolState {
            supported: statuses.proxy.supported,
            active: statuses.proxy.mode != "off",
            failed: statuses.proxy.error.is_some(),
            minutes_left: None,
        };
        let meetings = ToolState {
            supported: statuses.meetings.supported,
            active: statuses.meetings.mode != "off",
            failed: statuses.meetings.error.is_some(),
            minutes_left: None,
        };
        Some(Self {
            spanish: speaks_spanish(preferences.language),
            unread: app
                .try_state::<crate::inbox::Inbox>()
                .map_or(0, |inbox| inbox.count()),
            can_start_selected: (preferences.quick_start.activity
                && activity.supported
                && !activity.active)
                || (preferences.quick_start.caffeinate
                    && caffeinate.supported
                    && !caffeinate.active)
                || (preferences.quick_start.proxy && proxy.supported && !proxy.active),
            can_stop_selected: (preferences.quick_start.activity && activity.active)
                || (preferences.quick_start.caffeinate && caffeinate.active)
                || (preferences.quick_start.proxy && proxy.active),
            update_available: crate::updates::has_update(app),
            controlled_by: controlled_by(app),
            activity,
            caffeinate,
            proxy,
            meetings,
            recording: statuses.meetings.recording,
            window_hidden: crate::meetings::floating::hidden(app),
            bar: tray_icon::bar(),
        })
    }

    fn has_active_tool(&self) -> bool {
        self.activity.active || self.caffeinate.active || self.proxy.active || self.meetings.active || self.recording
    }

    fn badges(&self) -> Badges {
        Badges { running: self.has_active_tool(), unread: self.unread > 0 }
    }

    fn labels(&self) -> Labels {
        let (
            open,
            start_selected,
            stop_selected,
            quit,
            start_activity,
            stop_activity,
            start_caffeinate,
            stop_caffeinate,
            start_proxy,
            stop_proxy,
            start_meetings,
            stop_meetings,
            start_recording,
            stop_recording,
        ) = if self.spanish {
            (
                "Abrir panel",
                "Encender selección",
                "Apagar selección",
                "Salir de Lazy Worker",
                "Encender Parecer activo",
                "Apagar Parecer activo",
                "Encender Mantener despierto",
                "Apagar Mantener despierto",
                "Encender Internet compartido",
                "Apagar Internet compartido",
                "Detectar reuniones",
                "Dejar de detectar reuniones",
                "Grabar reunión",
                "Detener grabación",
            )
        } else {
            (
                "Open Panel",
                "Turn On Selected",
                "Turn Off Selected",
                "Quit Lazy Worker",
                "Turn On Appear active",
                "Turn Off Appear active",
                "Turn On Keep awake",
                "Turn Off Keep awake",
                "Turn On Shared Internet",
                "Turn Off Shared Internet",
                "Detect Meetings",
                "Stop Detecting Meetings",
                "Record Meeting",
                "Stop Recording",
            )
        };
        let tool_label = |tool: ToolState, start: &str, stop: &str| {
            let action = if tool.active { stop } else { start };
            let left = tool.minutes_left.map(|minutes| format!(" · {}", time_left(minutes, self.spanish))).unwrap_or_default();
            let suffix = match (tool.failed, self.spanish) {
                (false, _) => "",
                (true, true) => " – requiere atención",
                (true, false) => " – needs attention",
            };
            format!("{action}{left}{suffix}")
        };
        let controlled = match (self.controlled_by.as_slice(), self.spanish) {
            ([], _) => String::new(),
            ([name], true) => format!("Controlado por {name}"),
            ([name], false) => format!("Controlled by {name}"),
            (all, true) => format!("Controlado por {} dispositivos", all.len()),
            (all, false) => format!("Controlled by {} devices", all.len()),
        };
        let notifications = match (self.unread, self.spanish) {
            (0, _) => String::new(),
            (1, true) => "1 notificación nueva".into(),
            (1, false) => "1 new notification".into(),
            (count, true) => format!("{count} notificaciones nuevas"),
            (count, false) => format!("{count} new notifications"),
        };
        Labels {
            controlled,
            notifications,
            open: match (self.spanish, self.update_available) {
                (true, true) => "Abrir panel (actualización disponible)",
                (false, true) => "Open Panel (Update Available)",
                _ => open,
            },
            launcher: if self.spanish { "Buscador rápido" } else { "Quick Launcher" },
            start_selected,
            stop_selected,
            quit,
            activity: tool_label(self.activity, start_activity, stop_activity),
            caffeinate: tool_label(self.caffeinate, start_caffeinate, stop_caffeinate),
            proxy: tool_label(self.proxy, start_proxy, stop_proxy),
            meetings: tool_label(self.meetings, start_meetings, stop_meetings),
            record: if self.recording { stop_recording } else { start_recording },
            window: if self.spanish { "Mostrar ventana de la reunión" } else { "Show Meeting Window" },
            wb_screen: if self.spanish { "Anotar pantalla" } else { "Annotate Screen" },
            wb_board: if self.spanish { "Abrir pizarra" } else { "Open Board" },
        }
    }
}

struct Labels {
    controlled: String,
    notifications: String,
    open: &'static str,
    launcher: &'static str,
    start_selected: &'static str,
    stop_selected: &'static str,
    quit: &'static str,
    activity: String,
    caffeinate: String,
    proxy: String,
    meetings: String,
    record: &'static str,
    window: &'static str,
    wb_screen: &'static str,
    wb_board: &'static str,
}

struct Controls {
    menu: Menu<tauri::Wry>,
    /// A disabled line and its separator, first in the menu while a device controls this one.
    controlled: MenuItem<tauri::Wry>,
    controlled_separator: PredefinedMenuItem<tauri::Wry>,
    /// A line that opens the bell, before "Open Panel" while some notifications are not read.
    notifications: MenuItem<tauri::Wry>,
    open: MenuItem<tauri::Wry>,
    launcher: MenuItem<tauri::Wry>,
    start_selected: MenuItem<tauri::Wry>,
    stop_selected: MenuItem<tauri::Wry>,
    activity: MenuItem<tauri::Wry>,
    caffeinate: MenuItem<tauri::Wry>,
    proxy: MenuItem<tauri::Wry>,
    meetings: MenuItem<tauri::Wry>,
    record: MenuItem<tauri::Wry>,
    window: MenuItem<tauri::Wry>,
    wb_screen: MenuItem<tauri::Wry>,
    wb_board: MenuItem<tauri::Wry>,
    quit: MenuItem<tauri::Wry>,
    rendered: Mutex<MenuState>,
}

impl Controls {
    fn update(&self, app: &AppHandle, state: MenuState) -> tauri::Result<()> {
        let rendered = self.rendered.lock().unwrap().clone();
        if rendered == state {
            return Ok(());
        }
        let labels = state.labels();
        if rendered.controlled_by != state.controlled_by {
            let (was, is) = (!rendered.controlled_by.is_empty(), !state.controlled_by.is_empty());
            if is {
                self.controlled.set_text(&labels.controlled)?;
            }
            if is && !was {
                self.menu.insert(&self.controlled_separator, 0)?;
                self.menu.insert(&self.controlled, 0)?;
            } else if was && !is {
                self.menu.remove(&self.controlled)?;
                self.menu.remove(&self.controlled_separator)?;
            }
        }
        if rendered.unread != state.unread || rendered.spanish != state.spanish {
            let (was, is) = (rendered.unread > 0, state.unread > 0);
            if is {
                self.notifications.set_text(&labels.notifications)?;
            }
            // The controlled lines, when shown, stay first.
            let position = if state.controlled_by.is_empty() { 0 } else { 2 };
            if is && !was {
                self.menu.insert(&self.notifications, position)?;
            } else if was && !is {
                self.menu.remove(&self.notifications)?;
            }
        }
        if rendered.spanish != state.spanish || rendered.update_available != state.update_available {
            self.open.set_text(labels.open)?;
        }
        if rendered.spanish != state.spanish {
            self.launcher.set_text(labels.launcher)?;
            self.start_selected.set_text(labels.start_selected)?;
            self.stop_selected.set_text(labels.stop_selected)?;
            self.wb_screen.set_text(labels.wb_screen)?;
            self.wb_board.set_text(labels.wb_board)?;
            self.quit.set_text(labels.quit)?;
        }
        self.start_selected.set_enabled(state.can_start_selected)?;
        self.stop_selected.set_enabled(state.can_stop_selected)?;
        self.activity.set_text(labels.activity)?;
        self.activity.set_enabled(state.activity.supported)?;
        self.caffeinate.set_text(labels.caffeinate)?;
        self.caffeinate.set_enabled(state.caffeinate.supported)?;
        self.proxy.set_text(labels.proxy)?;
        self.proxy.set_enabled(state.proxy.supported)?;
        self.meetings.set_text(labels.meetings)?;
        self.meetings.set_enabled(state.meetings.supported)?;
        self.record.set_text(labels.record)?;
        self.record.set_enabled(state.meetings.supported)?;
        self.window.set_text(labels.window)?;
        self.window.set_enabled(state.window_hidden)?;
        if rendered.badges() != state.badges() || rendered.bar != state.bar {
            let tray = app
                .tray_by_id(TRAY_ID)
                .ok_or_else(|| io::Error::other("Missing status item"))?;
            tray_icon::draw(&tray, state.badges(), state.bar)?;
        }
        *self.rendered.lock().unwrap() = state;
        Ok(())
    }
}

pub fn install(app: &App) -> tauri::Result<()> {
    let state = MenuState::read(app.handle()).unwrap_or_default();
    let labels = state.labels();
    let item =
        |id: &str, label: &str, enabled| MenuItem::with_id(app, id, label, enabled, None::<&str>);
    let controls = Controls {
        menu: Menu::new(app)?,
        controlled: item(CONTROLLED, &labels.controlled, false)?,
        controlled_separator: PredefinedMenuItem::separator(app)?,
        notifications: item(NOTIFICATIONS, &labels.notifications, true)?,
        open: item(OPEN, labels.open, true)?,
        launcher: item(LAUNCHER, labels.launcher, true)?,
        start_selected: item(
            START_SELECTED,
            labels.start_selected,
            state.can_start_selected,
        )?,
        stop_selected: item(STOP_SELECTED, labels.stop_selected, state.can_stop_selected)?,
        activity: item(ACTIVITY, &labels.activity, state.activity.supported)?,
        caffeinate: item(CAFFEINATE, &labels.caffeinate, state.caffeinate.supported)?,
        proxy: item(PROXY, &labels.proxy, state.proxy.supported)?,
        meetings: item(MEETINGS, &labels.meetings, state.meetings.supported)?,
        record: item(RECORD, labels.record, state.meetings.supported)?,
        window: item(SHOW_WINDOW, labels.window, state.window_hidden)?,
        wb_screen: item(WB_SCREEN, labels.wb_screen, true)?,
        wb_board: item(WB_BOARD, labels.wb_board, true)?,
        quit: item(QUIT, labels.quit, true)?,
        rendered: Mutex::new(state.clone()),
    };
    let menu = &controls.menu;
    if !state.controlled_by.is_empty() {
        menu.append(&controls.controlled)?;
        menu.append(&controls.controlled_separator)?;
    }
    if state.unread > 0 {
        menu.append(&controls.notifications)?;
    }
    menu.append_items(&[
        &controls.open,
        &controls.launcher,
        &PredefinedMenuItem::separator(app)?,
        &controls.start_selected,
        &controls.stop_selected,
        &controls.activity,
        &controls.caffeinate,
        &controls.proxy,
    ])?;
    // A system that records no meetings does not list them, as the panel does not.
    if app.state::<crate::platform::System>().facts().can.meetings {
        menu.append_items(&[&controls.meetings, &controls.record, &controls.window])?;
    }
    menu.append_items(&[
        &PredefinedMenuItem::separator(app)?,
        &controls.wb_screen,
        &controls.wb_board,
        &PredefinedMenuItem::separator(app)?,
        &controls.quit,
    ])?;
    // The default macOS Quit item sends terminate: directly, bypassing Tauri's
    // ExitRequested event. Route Cmd+Q through the same save gate as the tray.
    if let Some(main) = app.menu() {
        let items = main.items()?;
        if let Some(application) = items.first().and_then(|item| item.as_submenu()) {
            let quit = PredefinedMenuItem::quit(app, None)?.text()?;
            for (index, entry) in application.items()?.iter().enumerate() {
                if let Some(item) = entry.as_predefined_menuitem() {
                    if item.text()? == quit {
                        controls.quit.set_accelerator(Some("Cmd+Q"))?;
                        application.remove_at(index)?;
                        application.insert(&controls.quit, index)?;
                        break;
                    }
                }
            }
        }
    }
    let tray = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("Lazy Worker")
        .menu(menu)
        .show_menu_on_left_click(!tray_icon::CLICK_OPENS_PANEL)
        .on_menu_event(handle_menu_event)
        .on_tray_icon_event(|tray, event| {
            let left = matches!(event, TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. });
            if tray_icon::CLICK_OPENS_PANEL && left {
                let _ = panel::show(tray.app_handle());
            }
        })
        .build(app)?;
    tray_icon::draw(&tray, state.badges(), state.bar)?;
    app.manage(controls);
    Ok(())
}

/// The names of the devices that have an open connection to this one, each once and in order.
fn controlled_by(app: &AppHandle) -> Vec<String> {
    let Some(service) = app.try_state::<crate::remote::service::Service>() else {
        return Vec::new();
    };
    let mut names: Vec<String> = service
        .controllers()
        .into_iter()
        .filter(|controller| controller.connected)
        .map(|controller| controller.name)
        .collect();
    names.sort();
    names
}

pub fn refresh(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(controls) = handle.try_state::<Controls>() else {
            return;
        };
        if let Some(state) = MenuState::read(&handle) {
            if let Err(error) = controls.update(&handle, state) {
                eprintln!("Could not update the status menu: {error}");
            }
        }
    });
}

enum Action {
    Record(bool),
    StartSelected,
    StopSelected,
    SetActive(ToolId, bool),
}

fn handle_menu_event(app: &AppHandle, event: MenuEvent) {
    let action = match event.id.as_ref() {
        OPEN => {
            if let Err(error) = panel::show(app) {
                eprintln!("Could not open the panel: {error}");
            }
            return;
        }
        LAUNCHER => {
            crate::launcher::open(app);
            return;
        }
        WB_SCREEN => {
            let _ = crate::whiteboard::host::start_screen(app);
            return;
        }
        WB_BOARD => {
            let _ = crate::whiteboard::host::open_board(app, true, None);
            return;
        }
        QUIT => {
            app.exit(0);
            return;
        }
        NOTIFICATIONS => {
            crate::notifications::open(app, None, "bell");
            return;
        }
        SHOW_WINDOW => {
            crate::meetings::floating::show(app);
            return refresh(app);
        }
        START_SELECTED => Action::StartSelected,
        STOP_SELECTED => Action::StopSelected,
        RECORD => Action::Record(!app.state::<Controls>().rendered.lock().unwrap().recording),
        ACTIVITY | CAFFEINATE | PROXY | MEETINGS => {
            let controls = app.state::<Controls>();
            let rendered = controls.rendered.lock().unwrap().clone();
            match event.id.as_ref() {
                ACTIVITY => Action::SetActive(ToolId::Activity, !rendered.activity.active),
                CAFFEINATE => Action::SetActive(ToolId::Caffeinate, !rendered.caffeinate.active),
                PROXY => Action::SetActive(ToolId::Proxy, !rendered.proxy.active),
                _ => Action::SetActive(ToolId::Meetings, !rendered.meetings.active),
            }
        }
        _ => return,
    };

    let app = app.clone();
    async_runtime::spawn_blocking(move || {
        if let Action::Record(start) = action {
            if start {
                // A menu click opens the same source picker as the panel. It never grants whole-device audio.
                if panel::show(&app).is_ok() {
                    let _ = app.emit_to("main", "meeting-record-requested", ());
                }
            } else if let Ok(tools) = app.state::<Controller>().lock() {
                tools.meetings.recorder().stop();
            }
            return refresh(&app);
        }
        if let Ok(mut tools) = app.state::<Controller>().lock() {
            match action {
                Action::Record(_) => {}
                Action::StartSelected => {
                    tools.start_selected();
                }
                Action::StopSelected => {
                    tools.stop_selected();
                }
                Action::SetActive(tool, active) => {
                    let current = tools.statuses();
                    let (supported, is_active) = match tool {
                        ToolId::Activity => {
                            (current.activity.supported, current.activity.mode != "off")
                        }
                        ToolId::Caffeinate => (
                            current.caffeinate.supported,
                            current.caffeinate.mode != "off",
                        ),
                        ToolId::Proxy => (current.proxy.supported, current.proxy.mode != "off"),
                        ToolId::Meetings => {
                            (current.meetings.supported, current.meetings.mode != "off")
                        }
                    };
                    // The tool can finish while AppKit is tracking the menu selection.
                    if supported && is_active != active {
                        tools.choose(tool, active);
                    }
                }
            }
        }
        refresh(&app);
    });
}

pub fn set_visible(app: &AppHandle, visible: bool) -> tauri::Result<()> {
    let tray = app
        .tray_by_id(TRAY_ID)
        .ok_or_else(|| io::Error::other("Missing status item"))?;
    tray_icon::set_visible(&tray, visible)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_says_who_controls_this_device_in_both_languages() {
        let mut state = MenuState::default();
        assert_eq!(state.labels().controlled, "");
        state.controlled_by = vec!["Studio".into()];
        assert_eq!(state.labels().controlled, "Controlled by Studio");
        state.controlled_by.push("Office".into());
        assert_eq!(state.labels().controlled, "Controlled by 2 devices");
        state.spanish = true;
        assert_eq!(state.labels().controlled, "Controlado por 2 dispositivos");
        state.controlled_by.pop();
        assert_eq!(state.labels().controlled, "Controlado por Studio");
    }

    #[test]
    fn a_running_timer_shows_what_is_left_and_a_failure_says_so_in_words() {
        assert_eq!(time_left(47, false), "47 min left");
        assert_eq!(time_left(65, false), "1 h 5 min left");
        assert_eq!(time_left(120, true), "faltan 2 h");
        let mut state = MenuState {
            caffeinate: ToolState { supported: true, active: true, failed: false, minutes_left: Some(47) },
            ..MenuState::default()
        };
        assert_eq!(state.labels().caffeinate, "Turn Off Keep awake · 47 min left");
        state.activity.failed = true;
        assert_eq!(state.labels().activity, "Turn On Appear active – needs attention");
        state.spanish = true;
        assert_eq!(state.labels().caffeinate, "Apagar Mantener despierto · faltan 47 min");
        assert_eq!(state.labels().activity, "Encender Parecer activo – requiere atención");
    }

    #[test]
    fn the_menu_counts_unread_notifications_in_both_languages() {
        let mut state = MenuState::default();
        assert_eq!(state.labels().notifications, "");
        state.unread = 1;
        assert_eq!(state.labels().notifications, "1 new notification");
        state.unread = 3;
        assert_eq!(state.labels().notifications, "3 new notifications");
        state.spanish = true;
        assert_eq!(state.labels().notifications, "3 notificaciones nuevas");
        state.unread = 1;
        assert_eq!(state.labels().notifications, "1 notificación nueva");
    }

    #[test]
    fn activity_dot_stays_visible_until_both_tools_stop() {
        let mut state = MenuState::default();
        state.activity.failed = true;
        state.can_start_selected = true;
        assert!(!state.has_active_tool());

        state.activity.active = true;
        assert!(state.has_active_tool());

        state.caffeinate.active = true;
        state.activity.active = false;
        assert!(state.has_active_tool());

        state.caffeinate.active = false;
        assert!(!state.has_active_tool());
    }
}
