use super::*;
use super::providers::gateway_event;
use super::settings::preferences_view;
use serde_json::json;

/// A remote origin whose level grants exactly `capabilities`.
const fn granting(capabilities: &[Capability]) -> Origin {
    Origin::Remote(Permissions { granted: Granted::of(capabilities), screen: false, files: None, peer: None })
}

const NONE: Origin = granting(&[]);
/// What the old Control permission gave.
const CONTROL: Origin = granting(&crate::capabilities::CONTROL);
const APPLICATIONS: Origin = granting(&[Capability::Applications]);
const ACTIONS: Origin = granting(&[Capability::Actions]);

const FILES_READ: Origin = Origin::Remote(Permissions { granted: Granted::of(&[]), screen: false, files: Some(FilesMode::Read), peer: None });
const FILES_WRITE: Origin = Origin::Remote(Permissions { granted: Granted::of(&[]), screen: false, files: Some(FilesMode::ReadWrite), peer: None });


fn request(value: Value) -> Request {
    serde_json::from_value(value).unwrap()
}

fn own_command_preferences() -> Preferences {
    let mut preferences = Preferences::default();
    preferences.proxy.apps[0].command = Some("echo {server}".into());
    preferences
}

fn allowed(
    origin: Origin,
    request: &Request,
    preferences: &Preferences,
) -> Result<(), &'static str> {
    origin.permits(request.access(preferences))
}

#[test]
fn remote_power_lets_control_turn_servers_until_the_person_here_turns_it_off() {
    let mut preferences = Preferences::default();
    let provider = request(json!({"command": "setProviderActive", "args": {"id": "p-kimi", "active": true}}));
    let pass_through = request(json!({"command": "setToolActive", "args": {"tool": "proxy", "active": false}}));
    let caffeinate = request(json!({"command": "setToolActive", "args": {"tool": "caffeinate", "active": true}}));
    // On by default.
    for turn in [&provider, &pass_through, &caffeinate] {
        assert_eq!(authorize(CONTROL, turn, &preferences), Ok(()));
    }
    preferences.proxy.remote_power = false;
    assert_eq!(authorize(CONTROL, &provider, &preferences), Err("remotePowerOff"));
    assert_eq!(authorize(CONTROL, &pass_through, &preferences), Err("remotePowerOff"));
    // It covers the servers only, and never the person here.
    assert_eq!(authorize(CONTROL, &caffeinate, &preferences), Ok(()));
    assert_eq!(authorize(Origin::Local, &provider, &preferences), Ok(()));
    // Without Control the old refusal comes first.
    assert_eq!(authorize(NONE, &provider, &preferences), Err("notPermitted"));
    // Only the person here changes it.
    let value = json!({"command": "setRemotePower", "args": {"allowed": true}});
    let parsed = request(value.clone());
    assert_eq!(parsed.access(&preferences), Access::LocalOnly, "{value}");
    assert!(!parsed.is_read() && !parsed.runs_on_viewer(), "{value}");
}

#[test]
fn a_remote_origin_without_permissions_is_refused_at_every_level() {
    let preferences = Preferences::default();
    let control = request(json!({"command": "getStatuses"}));
    let actions = request(json!({"command": "launchProxyApp", "args": {"id": "claude-app"}}));
    let local_only = request(json!({"command": "requestActivityAccessibility"}));
    let own = own_command_preferences();
    assert_eq!(allowed(NONE, &control, &preferences), Err("notPermitted"));
    assert_eq!(allowed(NONE, &actions, &preferences), Err("notPermitted"));
    let own_launch = request(json!({"command": "launchProxyApp", "args": {"id": "claude-app"}}));
    assert_eq!(allowed(NONE, &own_launch, &own), Err("notPermitted"));
    assert_eq!(allowed(NONE, &local_only, &preferences), Err("localOnly"));
    assert_eq!(allowed(Origin::Local, &local_only, &preferences), Ok(()));
}

#[test]
fn remote_control_cannot_save_commands_or_ask_for_accessibility() {
    let preferences = Preferences::default();
    for value in [
        json!({"command": "saveProxyApps", "args": {"apps": []}}),
        json!({"command": "requestActivityAccessibility"}),
    ] {
        assert_eq!(
            allowed(CONTROL, &request(value), &preferences),
            Err("localOnly")
        );
    }
}

#[test]
fn only_the_person_here_opens_a_client_through_the_pass_through_of_another_device() {
    let launch = request(json!({"command": "launchProxyApp", "args": {"id": "claude-app"}}));
    let mut preferences = Preferences::default();
    preferences.proxy.apps[0].route = proxy::Route::DevicePlan { device: "0123456789abcdef0123456789abcdef".into() };
    let all = Origin::Remote(Permissions { granted: Level::Full.granted(), screen: true, files: None, peer: None });
    assert_eq!(allowed(all, &launch, &preferences), Err("localOnly"));
    assert_eq!(allowed(Origin::Local, &launch, &preferences), Ok(()));
}

#[test]
fn a_proxy_client_with_its_own_command_needs_actions() {
    let launch = request(json!({"command": "launchProxyApp", "args": {"id": "claude-app"}}));
    let built_in = Preferences::default();
    assert_eq!(allowed(CONTROL, &launch, &built_in), Ok(()));
    let own = own_command_preferences();
    assert_eq!(allowed(CONTROL, &launch, &own), Err("notPermitted"));
    assert_eq!(allowed(ACTIONS, &launch, &own), Ok(()));
    // An id that does not exist falls to the launcher's own error.
    let unknown = request(json!({"command": "launchProxyApp", "args": {"id": "nope"}}));
    assert_eq!(unknown.access(&own), Access::Capability(Capability::PassThrough));
}

#[test]
fn actions_alone_does_not_grant_control() {
    let preferences = Preferences::default();
    let settings = request(json!({"command": "setTheme", "args": {"theme": "dark"}}));
    assert_eq!(
        allowed(ACTIONS, &settings, &preferences),
        Err("notPermitted")
    );
    assert_eq!(allowed(CONTROL, &settings, &preferences), Ok(()));
}

#[test]
fn the_running_processes_are_listed_only_for_the_person_here() {
    let preferences = Preferences::default();
    let list = request(json!({"command": "listCaffeinateProcesses"}));
    assert_eq!(allowed(CONTROL, &list, &preferences), Err("localOnly"));
    assert_eq!(allowed(Origin::Local, &list, &preferences), Ok(()));
}

#[test]
fn only_the_person_here_keeps_the_mac_awake_with_the_lid_closed_or_opens_it_at_login() {
    let preferences = Preferences::default();
    for (value, expected) in [
        (json!({"command": "setLidMode", "args": {"mode": "charger"}}), Err("localOnly")),
        (json!({"command": "setLidMode", "args": {"mode": "always"}}), Err("localOnly")),
        (json!({"command": "setLidMode", "args": {"mode": "sleep"}}), Ok(())),
        (json!({"command": "setLoginLaunch", "args": {"enabled": true}}), Err("localOnly")),
        (json!({"command": "setLoginLaunch", "args": {"enabled": false}}), Ok(())),
    ] {
        assert_eq!(allowed(CONTROL, &request(value.clone()), &preferences), expected, "{value}");
        assert_eq!(allowed(Origin::Local, &request(value), &preferences), Ok(()));
    }
}

#[test]
fn a_remote_lid_change_never_opens_the_administrator_prompt() {
    assert_eq!(
        CONTROL.lid_prompt(true, false),
        Err("lidNeedsLocalPermission")
    );
    assert_eq!(CONTROL.lid_prompt(true, true), Ok(false));
    assert_eq!(CONTROL.lid_prompt(false, false), Ok(false));
    assert_eq!(Origin::Local.lid_prompt(true, false), Ok(true));
    assert_eq!(Origin::Local.lid_prompt(false, false), Ok(false));
}

#[test]
fn device_management_is_local_only() {
    let preferences = Preferences::default();
    let devices = request(json!({"command": "getDevices"}));
    assert_eq!(allowed(CONTROL, &devices, &preferences), Err("localOnly"));
    assert_eq!(allowed(ACTIONS, &devices, &preferences), Err("localOnly"));
    assert_eq!(allowed(Origin::Local, &devices, &preferences), Ok(()));
}

/// One request for each capability, and the capability it needs.
fn capability_requests() -> Vec<(Value, Capability)> {
    vec![
        (json!({"command": "getStatuses"}), Capability::Tools),
        (json!({"command": "setTheme", "args": {"theme": "dark"}}), Capability::Tools),
        (json!({"command": "setToolActive", "args": {"tool": "caffeinate", "active": true}}), Capability::Awake),
        (json!({"command": "setActivityAwake", "args": {"awake": "always"}}), Capability::Awake),
        (json!({"command": "startCaffeinateFor", "args": {"seconds": 1800}}), Capability::Awake),
        (json!({"command": "setToolActive", "args": {"tool": "proxy", "active": true}}), Capability::PassThrough),
        (json!({"command": "getProxyNetwork"}), Capability::PassThrough),
        (json!({"command": "setProviderActive", "args": {"id": "p-kimi", "active": true}}), Capability::Providers),
        (json!({"command": "setHubShares", "args": {"shares": {"passThrough": true, "passThroughOn": true, "providers": []}}}), Capability::Hub),
        (json!({"command": "listApplications"}), Capability::Applications),
        (json!({"command": "runAction", "args": {"id": "a"}}), Capability::Actions),
        (json!({"command": "mailboxPoll"}), Capability::Mailbox),
        (json!({"command": "listMeetings", "args": {"filter": {}}}), Capability::Meetings),
        (json!({"command": "getScreenSharing"}), Capability::Screen),
        (json!({"command": "getAppMirrorStatus"}), Capability::UseApplications),
        (json!({"command": "getSmoothMirror"}), Capability::UseApplications),
    ]
}

#[test]
fn every_registered_capability_is_needed_by_a_request_and_each_level_authorizes_its_own() {
    let preferences = Preferences::default();
    let requests = capability_requests();
    // The registry has no capability that no request names, so the window lists nothing idle.
    for capability in Capability::ALL {
        assert!(requests.iter().any(|(_, needed)| *needed == capability), "{capability:?} is needed by nothing");
    }
    let origin = |level: Level| Origin::Remote(Permissions { granted: level.granted(), screen: false, files: None, peer: None });
    for (value, capability) in requests {
        let parsed = request(value.clone());
        assert_eq!(parsed.access(&preferences), Access::Capability(capability), "{value}");
        assert_eq!(authorize(origin(Level::Full), &parsed, &preferences), Ok(()), "{value}");
        assert_eq!(authorize(origin(Level::custom([capability])), &parsed, &preferences), Ok(()), "{value}");
        // Every other capability, without the one that brings this one along (using an application lists them).
        let brings = |other: Capability| capability == Capability::Applications && other == Capability::UseApplications;
        let others = Level::custom(Capability::ALL.into_iter().filter(|other| *other != capability && !brings(*other)));
        assert_eq!(authorize(origin(others), &parsed, &preferences), Err("notPermitted"), "{value}");
        let paired = authorize(origin(Level::Paired), &parsed, &preferences);
        assert_eq!(paired.is_ok(), capability == Capability::Mailbox, "{value}");
    }
    // What any paired device may ask, whatever its level, an empty Custom too: who answers, its tailnet
    // address, and the end of its own access.
    for value in [
        json!({"command": "getSession"}),
        json!({"command": "getTailnetAddress"}),
        json!({"command": "getSharedProviders"}),
        json!({"command": "leaveDevice"}),
        json!({"command": "getPairBackKey"}),
        json!({"command": "acceptPairBack", "args": {"offer": {"hosts": ["studio.local"]}}}),
    ] {
        let parsed = request(value.clone());
        assert_eq!(parsed.access(&preferences), Access::Paired, "{value}");
        for level in [Level::Paired, Level::custom([])] {
            assert_eq!(authorize(origin(level), &parsed, &preferences), Ok(()), "{value}");
        }
    }
    // No level reaches a Local-only request, the setting of a level among them.
    let set = request(json!({"command": "setPeerPermissions", "args": {"id": DEVICE, "level": {"kind": "full"}}}));
    assert_eq!(authorize(origin(Level::Full), &set, &preferences), Err("localOnly"));
    assert_eq!(authorize(Origin::Local, &set, &preferences), Ok(()));
    // Only the person at a device lets another one control it back.
    let back = request(json!({"command": "pairBack", "args": {"id": DEVICE, "level": {"kind": "full"}}}));
    assert_eq!(authorize(origin(Level::Full), &back, &preferences), Err("localOnly"));
    // Screen is a capability of the level: Full control covers it, Paired only does not. The shell and files are
    // never part of a level: the person here grants those apart, for a time.
    let screen = request(json!({"command": "getScreenSharing"}));
    assert_eq!(authorize(origin(Level::Full), &screen, &preferences), Ok(()));
    assert_eq!(authorize(origin(Level::Paired), &screen, &preferences), Err("notPermitted"));
    let files = request(json!({"command": "listFiles", "args": {"root": "r", "path": ""}}));
    assert_eq!(authorize(origin(Level::Full), &files, &preferences), Err("notPermitted"));
}

#[test]
fn the_preview_only_changes_its_own_window() {
    let open = request(json!({"command": "previewMeetingWindow"}));
    assert_eq!(plan(&Route::Local, &open), Plan::Here);
    assert_eq!(plan(&Route::Device(DEVICE.into()), &open), Plan::Refuse);
    assert_eq!(plan(&Route::Floating, &open), Plan::Refuse);
    let route = Route::of_window(meetings::floating::PREVIEW, |_| false).unwrap();
    assert_eq!(route, Route::Preview);
    assert_eq!(plan(&route, &open), Plan::Refuse);
    assert_eq!(plan(&route, &Request::WindowReady), Plan::Here);
    assert_eq!(plan(&route, &Request::HideMeetingWindow), Plan::Preview);
    assert_eq!(plan(&route, &request(json!({"command": "setMeetingWindow", "args": {}}))), Plan::Preview);
    for command in ["getMeetingsState", "getMeetingLive", "showMeetingWindow", "stopMeetingRecording", "getPreferences"] {
        assert_eq!(plan(&route, &request(json!({"command": command}))), Plan::Refuse);
    }
}

#[test]
fn the_floating_menu_window_only_reads_its_state_and_hands_choices_to_its_panel() {
    let state = json!({"size": "minimal", "opacity": 80, "text": "medium", "liveFormat": false, "actions": true});
    let open = request(json!({"command": "openFloatingMenu", "args": {"anchor": {"x": 150, "y": 9, "width": 28, "height": 28}, "state": state}}));
    let update = request(json!({"command": "updateFloatingMenu", "args": {"state": state}}));
    let close = request(json!({"command": "closeFloatingMenu", "args": {"escape": true}}));
    let read = request(json!({"command": "getFloatingMenu"}));
    let fit = request(json!({"command": "fitFloatingMenu", "args": {"width": 296, "height": 380}}));
    let act = request(json!({"command": "floatingMenuAction", "args": {"action": {"kind": "size", "size": "compact"}}}));
    // The panel and its preview open, update and close it.
    for request in [&open, &update, &close] {
        assert_eq!(plan(&Route::Floating, request), Plan::Here);
        assert_eq!(plan(&Route::Preview, request), Plan::Preview);
    }
    for request in [&read, &fit, &act] {
        assert_eq!(plan(&Route::Floating, request), Plan::Refuse);
        assert_eq!(plan(&Route::Preview, request), Plan::Refuse);
    }
    // The menu window has a route of its own, which reads, places itself, hands over a choice or closes.
    for label in [meetings::floating::menu::LABEL, meetings::floating::menu::PREVIEW] {
        assert_eq!(Route::of_window(label, |_| false), Ok(Route::FloatingMenu));
    }
    for request in [&read, &fit, &act, &close] {
        assert_eq!(plan(&Route::FloatingMenu, request), Plan::Here);
    }
    for value in [
        json!({"command": "getMeetingLive"}),
        json!({"command": "setMeetingLiveFormat", "args": {"on": true}}),
        json!({"command": "hideMeetingWindow"}),
        json!({"command": "windowReady"}),
    ] {
        assert_eq!(plan(&Route::FloatingMenu, &request(value.clone())), Plan::Refuse, "{value}");
    }
    assert_eq!(plan(&Route::FloatingMenu, &open), Plan::Refuse);
    // No other window sends any of them.
    for request in [&open, &update, &close, &read, &fit, &act] {
        assert_eq!(plan(&Route::Local, request), Plan::Refuse);
        assert_eq!(plan(&Route::Device(DEVICE.into()), request), Plan::Refuse);
        assert_eq!(plan(&Route::Launcher, request), Plan::Refuse);
    }
}

#[test]
fn assigning_a_speaker_requires_the_local_main_window() {
    let preferences = Preferences::default();
    let full = Origin::Remote(Permissions { granted: Level::Full.granted(), ..Permissions::default() });
    let command = |target: Value| json!({"command": "assignMeetingSpeaker", "args": {"meeting": "m1", "voice": "v1", "target": target}});
    for target in [json!({"kind":"self"}), json!({"kind":"known","id":"0123456789abcdef"})] {
        let assign = request(command(target));
        assert_eq!(plan(&Route::Local, &assign), Plan::Here);
        for route in [Route::Device(DEVICE.into()), Route::Floating, Route::Preview] {
            assert_eq!(plan(&route, &assign), Plan::Refuse);
        }
        assert_eq!(authorize(full, &assign, &preferences), Err("localOnly"));
        assert!(!assign.is_read());
        assert!(!assign.runs_on_viewer());
    }
    for target in [json!({"kind":"self","id":"v1"}), json!({"kind":"known"}), json!({"kind":"name","name":"Tú"})] {
        assert!(serde_json::from_value::<Request>(command(target)).is_err());
    }
}

#[test]
fn floating_edits_are_local_to_their_own_window() {
    let origin = |level: Level| Origin::Remote(Permissions { granted: level.granted(), ..Permissions::default() });
    let preferences = Preferences::default();
    for command in [
        Request::EditFloatingNotes { editing: true },
        Request::SetFloatingOpacity { opacity: 80 },
        Request::SaveFloatingNotes { id: "m1".into(), base: String::new(), notes: "a".into() },
    ] {
        assert_eq!(plan(&Route::Local, &command), Plan::Refuse);
        assert_eq!(plan(&Route::Device(DEVICE.into()), &command), Plan::Refuse);
        assert_eq!(plan(&Route::Floating, &command), Plan::Here);
        let saves = matches!(command, Request::SaveFloatingNotes { .. });
        assert_eq!(plan(&Route::Preview, &command), if saves { Plan::Refuse } else { Plan::Preview });
        assert_eq!(authorize(origin(Level::Full), &command, &preferences), Err("localOnly"));
        assert!(!command.is_read());
    }
}

#[test]
fn the_card_of_a_call_question_reads_it_and_answers_it_and_nothing_else() {
    assert_eq!(Route::of_window(meetings::floating::card::LABEL, |_| false), Ok(Route::MeetingCard));
    let read = request(json!({"command": "getMeetingCard"}));
    let fit = request(json!({"command": "fitMeetingCard", "args": {"width": 340, "height": 150}}));
    let answer = request(json!({"command": "answerMeetingPrompt", "args": {"record": true}}));
    for request in [&read, &fit, &answer] {
        assert_eq!(plan(&Route::MeetingCard, request), Plan::Here);
    }
    for value in [json!({"command": "getMeetingLive"}), json!({"command": "getMeetingsState"}), json!({"command": "startMeetingRecording", "args": {"source": "microphone"}}), json!({"command": "stopMeetingRecording"})] {
        assert_eq!(plan(&Route::MeetingCard, &request(value.clone())), Plan::Refuse, "{value}");
    }
    for request in [&read, &fit] {
        for route in [Route::Local, Route::Floating, Route::FloatingMenu, Route::Launcher, Route::Preview, Route::Device(DEVICE.into())] {
            assert_eq!(plan(&route, request), Plan::Refuse);
        }
    }
}

#[test]
fn floating_writes_name_the_meeting_they_touch_so_only_the_shown_one_passes() {
    let named = Request::NameMeetingSpeaker { meeting: "m1".into(), voice: "v1".into(), name: "Ana".into() };
    let rejected = Request::RejectMeetingName { meeting: "m2".into(), voice: "v1".into() };
    let titled = Request::UpdateMeeting { id: "m3".into(), change: meetings::model::Change { title: Some("A".into()), ..Default::default() } };
    let notes = Request::SaveFloatingNotes { id: "m4".into(), base: String::new(), notes: "a".into() };
    // A summary run is a paid call that replaces the summary: only the meeting the window shows.
    let updated = Request::UpdateMeetingSummary { id: "m5".into() };
    let regenerated = Request::RegenerateMeetingSummary { id: "m6".into(), engine: None, model: None, effort: None };
    for (request, meeting) in [(&named, "m1"), (&rejected, "m2"), (&titled, "m3"), (&notes, "m4"), (&updated, "m5"), (&regenerated, "m6")] {
        assert_eq!(plan(&Route::Floating, request), Plan::Here);
        assert_eq!(origin::floating_meeting(request), Some(meeting));
    }
    assert_eq!(origin::floating_meeting(&Request::GetMeetingLive), None);
    assert_eq!(origin::floating_meeting(&Request::StopMeetingRecording), None);
}

#[test]
fn the_floating_window_sends_its_own_controls_and_nothing_else() {
    let local = Route::of_window("main", |_| false);
    assert_eq!(local, Ok(Route::Local));
    let floating = Route::of_window(meetings::floating::LABEL, |_| false);
    assert_eq!(floating, Ok(Route::Floating));
    let route = Route::Floating;
    for value in [
        json!({"command": "windowReady"}),
        json!({"command": "getMeetingsState"}),
        json!({"command": "getMeetingLive"}),
        json!({"command": "retryMeetingTranscription", "args": {"id": "m1"}}),
        json!({"command": "pauseMeetingRecording", "args": {"paused": true}}),
        json!({"command": "resumeMeetingRecording", "args": {"id": "m1"}}),
        json!({"command": "stopMeetingRecording"}),
        json!({"command": "updateMeetingSummary", "args": {"id": "m1"}}),
        json!({"command": "setMeetingLiveFormat", "args": {"on": true}}),
        json!({"command": "setMeetingWindow", "args": {"size": "minimal"}}),
        json!({"command": "hideMeetingWindow"}),
        json!({"command": "openMeetingInApp", "args": {"id": "m1"}}),
        // The proposed title, accepted, and a marked line.
        json!({"command": "updateMeeting", "args": {"id": "m1", "change": {"title": "Plan"}}}),
        json!({"command": "updateMeeting", "args": {"id": "m1", "change": {"mark": {"segment": 3, "marked": true}}}}),
    ] {
        assert_eq!(plan(&route, &request(value.clone())), Plan::Here, "{value}");
    }
    // It starts no recording, reads no library, changes no setting, and shows no other window.
    for value in [
        json!({"command": "getMeetingSources"}),
        json!({"command": "createMeetingNotes"}),
        json!({"command": "startMeetingRecording", "args": {"source": "microphone"}}),
        json!({"command": "getMeeting", "args": {"id": "m1"}}),
        json!({"command": "listMeetings", "args": {"filter": {}}}),
        json!({"command": "updateMeeting", "args": {"id": "m1", "change": {"notes": "x"}}}),
        json!({"command": "updateMeeting", "args": {"id": "m1", "change": {"title": "Plan", "folder": ""}}}),
        json!({"command": "updateMeeting", "args": {"id": "m1", "change": {"resetSummary": true}}}),
        json!({"command": "saveMeetingsSettings", "args": {"settings": {}}}),
        json!({"command": "showMeetingWindow"}),
        json!({"command": "previewMeetingWindow"}),
        json!({"command": "getPreferences"}),
        json!({"command": "setToolActive", "args": {"tool": "meetings", "active": true}}),
        json!({"command": "unlockMeetings"}),
    ] {
        assert_eq!(plan(&route, &request(value.clone())), Plan::Refuse, "{value}");
    }
}

#[test]
fn the_launcher_window_runs_only_its_allowed_actions_and_never_accepts_remote_origins() {
    let launcher = Route::of_window(crate::launcher::LABEL, |_| false);
    assert_eq!(launcher, Ok(Route::Launcher));
    let route = Route::Launcher;
    for value in [
        json!({"command": "windowReady"}),
        json!({"command": "getViewer"}),
        json!({"command": "getLauncherSnapshot"}),
        json!({"command": "refreshLauncher"}),
        json!({"command": "hideLauncher", "args": {"restoreFocus": true}}),
        json!({"command": "resizeLauncher", "args": {"height": 320.0}}),
        json!({"command": "setHideWhileSharing", "args": {"enabled": false}}),
        json!({"command": "openInApp", "args": {"route": "proxy"}}),
        json!({"command": "setToolActive", "args": {"tool": "caffeinate", "active": true}}),
        json!({"command": "startCaffeinateFor", "args": {"seconds": 1800}}),
        json!({"command": "startSelectedTools"}),
        json!({"command": "stopSelectedTools"}),
        json!({"command": "launchProxyApp", "args": {"id": "claude-app"}}),
        json!({"command": "useApplication", "args": {"id": DEVICE, "bundleId": "com.microsoft.teams2"}}),
        json!({"command": "openScreen", "args": {"id": DEVICE}}),
        json!({"command": "openShell", "args": {"id": DEVICE}}),
        json!({"command": "runAction", "args": {"id": "a1"}}),
    ] {
        assert_eq!(plan(&route, &request(value.clone())), Plan::Here, "{value}");
    }
    // Destructive or pairing/admin requests are refused from the launcher window.
    for value in [
        json!({"command": "cutAllAccess"}),
        json!({"command": "setHideWhileSharing", "args": {"enabled": true}}),
        json!({"command": "setSharingException", "args": {"what": "boards", "enabled": true}}),
        json!({"command": "deleteProviderServer", "args": {"id": "p1"}}),
        json!({"command": "deleteAction", "args": {"id": "a1"}}),
        json!({"command": "deleteMeeting", "args": {"id": "m1"}}),
        json!({"command": "saveProxyApps", "args": {"apps": []}}),
        json!({"command": "setLauncherShortcut", "args": {"shortcut": {"enabled": true, "alt": true, "cmd": false, "ctrl": false, "shift": false, "key": "space"}}}),
        json!({"command": "setWhiteboardShortcut", "args": {"shortcut": {"enabled": true, "alt": true, "cmd": false, "ctrl": false, "shift": false, "key": "space"}}}),
    ] {
        assert_eq!(plan(&route, &request(value.clone())), Plan::Refuse, "{value}");
    }
    // Every launcher management request is LocalOnly and blocked from remote device windows.
    let preferences = Preferences::default();
    let full = Origin::Remote(Permissions { granted: Level::Full.granted(), ..Permissions::default() });
    for value in [
        json!({"command": "getLauncherSnapshot"}),
        json!({"command": "getLauncherStatus"}),
        json!({"command": "getWhiteboardStatus"}),
        json!({"command": "refreshLauncher"}),
        json!({"command": "openLauncher"}),
        json!({"command": "hideLauncher", "args": {}}),
        json!({"command": "resizeLauncher", "args": {"height": 300.0}}),
        json!({"command": "openInApp", "args": {"route": "proxy"}}),
        json!({"command": "setLauncherShortcut", "args": {"shortcut": {"enabled": true, "alt": true, "cmd": false, "ctrl": false, "shift": false, "key": "space"}}}),
        json!({"command": "setWhiteboardShortcut", "args": {"shortcut": {"enabled": true, "alt": true, "cmd": false, "ctrl": false, "shift": false, "key": "space"}}}),
    ] {
        let req = request(value.clone());
        assert_eq!(authorize(full, &req, &preferences), Err("localOnly"), "{value}");
        assert_eq!(plan(&Route::Device(DEVICE.into()), &req), Plan::Refuse, "{value}");
    }
}

#[test]
fn a_device_reads_meetings_with_their_capability_and_everything_else_stays_local() {
    let preferences = Preferences::default();
    const MEETINGS: Origin = granting(&[Capability::Meetings]);
    let reads = [
        json!({"command": "listMeetings", "args": {"filter": {}}}),
        json!({"command": "getMeeting", "args": {"id": "m1"}}),
        json!({"command": "searchMeetings", "args": {"query": "launch", "filter": {}}}),
    ];
    for value in reads {
        let parsed = request(value.clone());
        assert_eq!(parsed.access(&preferences), Access::Capability(Capability::Meetings), "{value}");
        assert_eq!(allowed(MEETINGS, &parsed, &preferences), Ok(()), "{value}");
        assert_eq!(allowed(CONTROL, &parsed, &preferences), Err("notPermitted"), "{value}");
        assert_eq!(allowed(NONE, &parsed, &preferences), Err("notPermitted"), "{value}");
        // A remote read of a meeting is logged, and it runs on the device of the window.
        assert!(!parsed.is_read() && !parsed.runs_on_viewer() && parsed.may_be_called_remotely(), "{value}");
    }
    // Recording, the vault, settings, changes, and voices belong to the person here, also for Full control.
    let local = [
        json!({"command": "getMeetingsState"}),
        json!({"command": "getMeetingSources"}),
        json!({"command": "createMeetingNotes"}),
        json!({"command": "startMeetingRecording", "args": {"source": "microphone"}}),
        json!({"command": "stopMeetingRecording"}),
        json!({"command": "pauseMeetingRecording", "args": {"paused": true}}),
        // The live transcript and the floating window are the person's here: a remote window never shows them.
        json!({"command": "getMeetingLive"}),
        json!({"command": "retryMeetingTranscription", "args": {"id": "m1"}}),
        json!({"command": "setMeetingWindow", "args": {"size": "compact"}}),
        json!({"command": "showMeetingWindow"}),
        json!({"command": "previewMeetingWindow"}),
        json!({"command": "hideMeetingWindow"}),
        json!({"command": "openMeetingInApp", "args": {"id": "m1"}}),
        json!({"command": "answerMeetingPrompt", "args": {"record": true}}),
        json!({"command": "resumeMeetingRecording", "args": {"id": "m1"}}),
        json!({"command": "splitMeeting", "args": {"id": "m1", "segment": 3}}),
        json!({"command": "joinMeetings", "args": {"id": "m1", "other": "m2"}}),
        json!({"command": "saveMeetingsSettings", "args": {"settings": {}}}),
        json!({"command": "setMeetingEngine", "args": {"role": "format", "profile": {"engine": {"kind": "unset"}}}}),
        json!({"command": "testMeetingEngine", "args": {"role": "summary"}}),
        json!({"command": "listMeetingModels", "args": {"plan": "chatgpt"}}),
        json!({"command": "regenerateMeetingSummary", "args": {"id": "m1"}}),
        json!({"command": "processMeetingAgain", "args": {"id": "m1"}}),
        json!({"command": "startMeetingPlanSignIn", "args": {"plan": "chatgpt"}}),
        json!({"command": "openMeetingPlanPage", "args": {"plan": "copilot"}}),
        json!({"command": "cancelMeetingPlanSignIn"}),
        json!({"command": "pollMeetingPlanSignIn"}),
        json!({"command": "connectMeetingClaude"}),
        json!({"command": "checkMeetingClaude"}),
        json!({"command": "signOutMeetingPlan", "args": {"plan": "copilot"}}),
        json!({"command": "updateMeetingSummary", "args": {"id": "m1"}}),
        json!({"command": "setMeetingLiveFormat", "args": {"on": true}}),
        json!({"command": "setMeetingAutoOrganize", "args": {"on": false}}),
        json!({"command": "getMeetingOrganization"}),
        json!({"command": "organizeMeetings", "args": {"op": {"op": "renameTag", "from": "a", "to": "b"}}}),
        json!({"command": "reorganizeMeetings", "args": {"step": {"step": "estimate", "criteria": null, "extra": "by client"}}}),
        json!({"command": "downloadMeetingModel", "args": {"model": "embedding"}}),
        json!({"command": "pauseMeetingModel", "args": {"model": "embedding"}}),
        json!({"command": "cancelMeetingModel", "args": {"model": "embedding"}}),
        json!({"command": "deleteMeetingModel", "args": {"model": "embedding"}}),
        json!({"command": "unlockMeetings"}),
        json!({"command": "lockMeetings"}),
        json!({"command": "createMeetingRecoveryPhrase"}),
        json!({"command": "recoverMeetings", "args": {"phrase": "word"}}),
        json!({"command": "updateMeeting", "args": {"id": "m1", "change": {"title": "x"}}}),
        json!({"command": "deleteMeeting", "args": {"id": "m1"}}),
        json!({"command": "keepOnlyMeetingSummary", "args": {"id": "m1"}}),
        json!({"command": "saveMeetingFolders", "args": {"folders": []}}),
        json!({"command": "copyMeeting", "args": {"id": "m1", "language": "es"}}),
        json!({"command": "exportMeeting", "args": {"id": "m1", "language": "en"}}),
        json!({"command": "listMeetingVoices"}),
        json!({"command": "renameMeetingVoice", "args": {"id": "v1", "name": "Laura"}}),
        json!({"command": "deleteMeetingVoice", "args": {"id": "v1"}}),
        json!({"command": "getMyMeetingVoice"}),
        json!({"command": "listMyMeetingVoiceInputs"}),
        json!({"command": "watchMyMeetingVoice"}),
        json!({"command": "cancelMyMeetingVoice"}),
        json!({"command": "deleteMyMeetingVoice"}),
        json!({"command": "getMeetingGlossary"}),
        json!({"command": "saveMeetingGlossary", "args": {"words": ["Laura"]}}),
        json!({"command": "nameMeetingSpeaker", "args": {"meeting": "m1", "voice": "v1", "name": "Laura"}}),
        json!({"command": "rejectMeetingName", "args": {"meeting": "m1", "voice": "v1"}}),
        // Detection can start a recording by itself, so another device never turns it on or arms it.
        json!({"command": "setToolActive", "args": {"tool": "meetings", "active": true}}),
        json!({"command": "setToolActive", "args": {"tool": "meetings", "active": false}}),
        json!({"command": "setQuickStart", "args": {"tool": "meetings", "include": true}}),
    ];
    for value in local {
        let parsed = request(value.clone());
        assert_eq!(parsed.access(&preferences), Access::LocalOnly, "{value}");
        assert_eq!(allowed(MEETINGS, &parsed, &preferences), Err("localOnly"), "{value}");
        assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()), "{value}");
        assert!(!parsed.runs_on_viewer(), "{value}");
    }
    // Copying the selected text of a meeting view runs where the person is, and no other device sends it.
    let copy = request(json!({"command": "copyMeetingText", "args": {"text": "x"}}));
    assert_eq!(copy.access(&preferences), Access::LocalOnly);
    assert_eq!(allowed(MEETINGS, &copy, &preferences), Err("localOnly"));
    assert!(copy.runs_on_viewer());
    // The Devices view cannot reach the state of a recording or the vault of another device.
    assert!(!request(json!({"command": "getMeetingsState"})).may_be_called_remotely());
    // Taking Meetings out of Quick start is a plain setting.
    let off = request(json!({"command": "setQuickStart", "args": {"tool": "meetings", "include": false}}));
    assert_eq!(off.access(&preferences), Access::Capability(Capability::Tools));
    // Reads that change nothing are not logged.
    assert!(request(json!({"command": "getMeetingsState"})).is_read());
    assert!(request(json!({"command": "getMeetingSources"})).is_read());
    assert!(!request(json!({"command": "createMeetingNotes"})).is_read());
    assert!(!request(json!({"command": "startMeetingRecording", "args": {"source": "microphone"}})).is_read());
    assert!(serde_json::from_value::<Request>(json!({"command": "startMeetingRecording"})).is_err());
}

#[test]
fn another_device_never_reads_the_settings_of_meetings() {
    let mut preferences = Preferences::default();
    preferences.meetings.summary.engine = meetings::settings::Engine::Plan { plan: meetings::settings::Plan::Chatgpt, model: None };
    let remote = preferences_view(&preferences, CONTROL).unwrap();
    assert_eq!(remote["meetings"], json(meetings::Settings::default()).unwrap());
    let local = preferences_view(&preferences, Origin::Local).unwrap();
    assert_eq!(local["meetings"]["summary"]["engine"], json!({"kind": "plan", "plan": "chatgpt"}));
}

#[test]
fn the_mailbox_needs_its_own_permission_and_its_local_side_stays_local() {
    let preferences = Preferences::default();
    let id = "0123456789abcdef0123456789abcdef";
    let mailbox = Origin::Remote(Permissions { granted: Granted::of(&[Capability::Mailbox]), screen: false, files: None, peer: PeerId::parse(id) });
    assert!(!crate::remote::peers::PeerPermissions::default().allows(Capability::Mailbox));
    let device = || json!({ "device": id });
    let remote = [
        (json!({"command": "mailboxPut", "args": {"id": id, "text": "hi"}}), false),
        (json!({"command": "mailboxBegin", "args": {"id": id, "name": "a", "size": 1}}), false),
        (json!({"command": "mailboxWrite", "args": {"uploadId": id, "offset": 0, "data": ""}}), false),
        (json!({"command": "mailboxFinish", "args": {"uploadId": id}}), false),
        (json!({"command": "mailboxAbort", "args": {"uploadId": id}}), false),
        (json!({"command": "mailboxPoll"}), true),
        (json!({"command": "mailboxPutSecret", "args": {"id": id, "text": "sk-1"}}), false),
        (json!({"command": "mailboxPollSecrets"}), true),
        (json!({"command": "mailboxRead", "args": {"id": id, "offset": 0}}), true),
        (json!({"command": "mailboxAck", "args": {"ids": [id]}}), false),
    ];
    for (value, read) in remote {
        let parsed = request(value.clone());
        assert_eq!(parsed.access(&preferences), Access::Capability(Capability::Mailbox), "{value}");
        for origin in [NONE, CONTROL, ACTIONS, FILES_WRITE] {
            assert_eq!(allowed(origin, &parsed, &preferences), Err("notPermitted"), "{value}");
        }
        assert_eq!(allowed(mailbox, &parsed, &preferences), Ok(()), "{value}");
        assert_eq!(parsed.is_read(), read, "{value}");
        assert!(!parsed.runs_on_viewer());
        // A window that controls a device never sends them: only the app does, for its own mailbox.
        assert!(parsed.is_controller_side());
    }
    let local = [
        (json!({"command": "mailboxList", "args": {"party": device()}}), true),
        (json!({"command": "mailboxSummary"}), true),
        (json!({"command": "mailboxCheck", "args": {"party": device()}}), false),
        (json!({"command": "mailboxSendText", "args": {"party": {"peer": id}, "text": "hi"}}), false),
        (json!({"command": "mailboxSendText", "args": {"party": device(), "text": "sk-1", "secret": true}}), false),
        (json!({"command": "mailboxCopySecret", "args": {"party": {"peer": id}, "id": id}}), false),
        (json!({"command": "mailboxSendPaths", "args": {"party": device(), "paths": ["/tmp/x"]}}), false),
        (json!({"command": "mailboxPaste", "args": {"party": device()}}), false),
        (json!({"command": "mailboxCancel", "args": {"party": device(), "id": id}}), false),
        (json!({"command": "mailboxRetry", "args": {"party": device(), "id": id}}), false),
        (json!({"command": "mailboxRemove", "args": {"party": device(), "id": id}}), false),
        (json!({"command": "mailboxClear", "args": {"party": device()}}), false),
        (json!({"command": "mailboxMarkRead", "args": {"party": device()}}), false),
        (json!({"command": "mailboxReveal", "args": {"party": device(), "id": id}}), false),
        (json!({"command": "mailboxOpen", "args": {"party": device(), "id": id}}), false),
        (json!({"command": "mailboxSetFolder", "args": {"folder": null}}), false),
    ];
    for (value, read) in local {
        let parsed = request(value.clone());
        assert_eq!(allowed(mailbox, &parsed, &preferences), Err("localOnly"), "{value}");
        assert_eq!(allowed(CONTROL, &parsed, &preferences), Err("localOnly"), "{value}");
        assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()), "{value}");
        assert_eq!(parsed.is_read(), read, "{value}");
        assert!(!parsed.runs_on_viewer());
        assert!(parsed.is_controller_side());
        assert_eq!(plan(&Route::Device(id.into()), &parsed), Plan::Refuse);
    }
    assert!(request(json!({"command": "mailboxWrite", "args": {"uploadId": id, "offset": 0, "data": ""}})).is_file_chunk());
    assert!(request(json!({"command": "mailboxRead", "args": {"id": id, "offset": 0}})).is_file_chunk());
}

#[test]
fn the_bell_and_its_settings_are_local_only() {
    let preferences = Preferences::default();
    for value in [
        json!({"command": "listNotifications"}),
        json!({"command": "dismissNotifications", "args": {"ids": ["1-2-3"]}}),
        json!({"command": "dismissNotificationRoute", "args": {"route": "settings", "kind": "update"}}),
        json!({"command": "clearNotifications"}),
        json!({"command": "recordNotification", "args": {"kind": "error", "key": "caffeinate", "route": "caffeinate"}}),
        json!({"command": "setNotificationPreferences", "args": {"mode": "app", "sound": true, "soundName": "glass"}}),
        json!({"command": "playNotificationSound", "args": {"soundName": "tink"}}),
        json!({"command": "getNotificationPermission"}),
        json!({"command": "requestNotificationPermission"}),
        json!({"command": "openNotificationSettings"}),
    ] {
        let request = request(value);
        assert_eq!(allowed(CONTROL, &request, &preferences), Err("localOnly"));
        assert_eq!(allowed(Origin::Local, &request, &preferences), Ok(()));
        assert!(!request.runs_on_viewer());
        assert!(!request.is_controller_side());
    }
    assert!(request(json!({"command": "listNotifications"})).is_read());
    assert!(request(json!({"command": "getNotificationPermission"})).is_read());
    assert!(!request(json!({"command": "openNotificationSettings"})).is_read());
    assert!(!request(json!({"command": "clearNotifications"})).is_read());
}

#[test]
fn the_webview_may_add_only_errors_and_notes() {
    for kind in ["message", "update"] {
        let value = json!({"command": "recordNotification", "args": {"kind": kind, "key": "x", "route": null}});
        assert!(serde_json::from_value::<Request>(value).is_err());
    }
}

#[test]
fn every_device_management_request_is_local_only() {
    let preferences = Preferences::default();
    let id = "0123456789abcdef0123456789abcdef";
    for value in [
        json!({"command": "getDevices"}),
        json!({"command": "getRemoteLog"}),
        json!({"command": "setPeerPermissions", "args": {"id": id, "level": {"kind": "full"}, "screen": true}}),
        json!({"command": "removePeer", "args": {"id": id}}),
        json!({"command": "openPairing", "args": {"level": {"kind": "custom", "capabilities": ["tools"]}, "screen": true}}),
        json!({"command": "closePairing"}),
        json!({"command": "pairDevice", "args": {"user": "me", "host": "studio.local", "port": 22, "code": "123456"}}),
        json!({"command": "pairDevice", "args": {"user": "me", "host": "studio.local", "code": "123456"}}),
        json!({"command": "pairDevice", "args": {"user": "device", "host": "pc.local", "code": "123456", "dials": "0123456789abcdef0123456789abcdef"}}),
        json!({"command": "forgetDevice", "args": {"id": id}}),
        json!({"command": "cutAllAccess"}),
        json!({"command": "disableRemoteAccess"}),
        json!({"command": "enableRemoteAccess"}),
        json!({"command": "installSshClient"}),
        json!({"command": "openSharingSettings"}),
        json!({"command": "enableScreenSharing"}),
        json!({"command": "disableScreenSharing"}),
        json!({"command": "openScreenSharingSettings"}),
        json!({"command": "openScreen", "args": {"id": id}}),
        json!({"command": "requestAppMirrorAccess", "args": {"permission": "screenRecording"}}),
        json!({"command": "getOldDisplays"}),
        json!({"command": "forgetOldDisplays"}),
        json!({"command": "useApplication", "args": {"id": id, "bundleId": "com.apple.TextEdit"}}),
        json!({"command": "getAppMirrors"}),
        json!({"command": "endAppMirror", "args": {"id": id, "bundleId": "com.apple.TextEdit"}}),
        json!({"command": "getAppMirrorQuickStart"}),
        json!({"command": "setAppMirrorQuickStart", "args": {"id": id, "bundleId": "com.apple.TextEdit", "on": true}}),
        json!({"command": "setSmoothMirror", "args": {"on": true}}),
    ] {
        let parsed = request(value);
        for origin in [NONE, CONTROL, ACTIONS, Origin::Remote(Permissions { granted: Level::from_legacy(true, true, true, false).granted(), screen: false, files: None, peer: None })] {
            assert_eq!(allowed(origin, &parsed, &preferences), Err("localOnly"));
        }
        assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()));
    }
}

#[test]
fn a_remote_origin_cannot_change_where_the_proxy_listens_or_read_its_requests() {
    let preferences = Preferences::default();
    for value in [
        json!({"command": "setProxyRole", "args": {"role": "server"}}),
        json!({"command": "setProxyPort", "args": {"port": 9000}}),
        json!({"command": "getProxyPeers"}),
        json!({"command": "getProxyLog"}),
    ] {
        let parsed = request(value);
        let both = Origin::Remote(Permissions { granted: Level::from_legacy(true, true, true, false).granted(), screen: false, files: None, peer: None });
        assert_eq!(allowed(CONTROL, &parsed, &preferences), Err("localOnly"));
        assert_eq!(allowed(both, &parsed, &preferences), Err("localOnly"));
        assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()));
    }
}

#[test]
fn control_turns_the_pass_through_and_the_other_tools_on_or_off() {
    let preferences = Preferences::default();
    for value in [
        json!({"command": "setToolActive", "args": {"tool": "proxy", "active": true}}),
        json!({"command": "setToolActive", "args": {"tool": "proxy", "active": false}}),
        json!({"command": "setToolActive", "args": {"tool": "activity", "active": true}}),
        json!({"command": "setToolActive", "args": {"tool": "caffeinate", "active": true}}),
    ] {
        let parsed = request(value);
        assert_eq!(allowed(CONTROL, &parsed, &preferences), Ok(()));
        assert_eq!(allowed(NONE, &parsed, &preferences), Err("notPermitted"));
    }
}

#[test]
fn a_remote_read_hides_stored_commands_and_says_which_apps_have_one() {
    let secret = "curl -H 'Authorization: sk-secret-123' {server}";
    let mut preferences = Preferences::default();
    preferences.proxy.apps[0].command = Some(secret.into());
    let remote = preferences_view(&preferences, CONTROL).unwrap();
    assert!(!remote.to_string().contains("sk-secret-123"));
    let apps = remote["proxy"]["apps"].as_array().unwrap();
    assert_eq!(apps[0]["command"], Value::Null);
    assert_eq!(apps[0]["custom"], json!(true));
    assert_eq!(apps[1]["custom"], json!(false));
    let local = preferences_view(&preferences, Origin::Local).unwrap();
    assert_eq!(local["proxy"]["apps"][0]["command"], json!(secret));
    assert_eq!(local["proxy"]["apps"][0]["custom"], json!(true));
    assert_eq!(local["proxy"]["apps"][1]["custom"], json!(false));
}

#[test]
fn only_the_main_window_is_local() {
    assert!(matches!(Origin::of_window("main"), Ok(Origin::Local)));
    for label in ["remote-x", "", "Main", "main2"] {
        assert!(Origin::of_window(label).is_err());
    }
}

#[test]
fn requests_use_the_shape_the_webview_sends() {
    assert!(matches!(
        request(json!({"command": "getPreferences"})),
        Request::GetPreferences
    ));
    assert!(matches!(
        request(json!({"command": "getPreferences", "args": null})),
        Request::GetPreferences
    ));
    assert!(matches!(
        request(
            json!({"command": "setQuickStart", "args": {"tool": "proxy", "include": true}})
        ),
        Request::SetQuickStart {
            tool: ToolId::Proxy,
            include: true
        }
    ));
    assert!(matches!(
        request(json!({"command": "setSeenVersion", "args": {"version": null}})),
        Request::SetSeenVersion { version: None }
    ));
    assert!(matches!(
        request(json!({"command": "setPinnedTools", "args": {"tools": ["proxy", "activity"]}})),
        Request::SetPinnedTools { ref tools } if tools == &[ToolId::Proxy, ToolId::Activity]
    ));
    assert!(serde_json::from_value::<Request>(
        json!({"command": "setPinnedTools", "args": {"tools": ["nothing"]}})
    )
    .is_err());
    assert!(serde_json::from_value::<Request>(
        json!({"command": "savePreferences", "args": {}})
    )
    .is_err());
}

const DEVICE: &str = "0123456789abcdef0123456789abcdef";
const OTHER: &str = "fedcba9876543210fedcba9876543210";

fn route(label: &str) -> Result<Route, &'static str> {
    Route::of_window(label, |id| id == DEVICE)
}

#[test]
fn a_window_is_routed_by_its_label_and_by_the_devices_this_one_controls() {
    assert_eq!(route("main"), Ok(Route::Local));
    assert_eq!(route(&format!("remote-{DEVICE}")), Ok(Route::Device(DEVICE.into())));
    // A device this one does not control, and every label that is not exactly ours.
    for label in [
        format!("remote-{OTHER}"),
        "remote-".to_owned(),
        "remote-short".to_owned(),
        format!("remote-{}", DEVICE.to_uppercase()),
        format!("remote-{DEVICE}0"),
        format!("remote-{DEVICE} "),
        format!("Remote-{DEVICE}"),
        format!("remote-../{}", &DEVICE[..29]),
        format!("main-{DEVICE}"),
        String::new(),
        "main2".to_owned(),
        "other".to_owned(),
    ] {
        assert_eq!(route(&label), Err("notPermitted"), "{label}");
    }
}

#[test]
fn a_remote_window_forwards_everything_but_what_is_about_the_viewer() {
    let device = Route::Device(DEVICE.into());
    let forwarded = [
        json!({"command": "getStatuses"}),
        json!({"command": "getPreferences"}),
        json!({"command": "setToolActive", "args": {"tool": "proxy", "active": true}}),
        json!({"command": "getDevices"}),
        json!({"command": "forgetDevice", "args": {"id": OTHER}}),
        json!({"command": "getSession"}),
        json!({"command": "saveProxyApps", "args": {"apps": []}}),
    ];
    for value in forwarded {
        assert_eq!(plan(&device, &request(value)), Plan::Forward(DEVICE.into()));
    }
    for value in [json!({"command": "getSystemLanguage"}), json!({"command": "getViewer"})] {
        assert_eq!(plan(&device, &request(value)), Plan::Here);
    }
}

#[test]
fn the_main_window_runs_everything_here() {
    for value in [
        json!({"command": "getStatuses"}),
        json!({"command": "getViewer"}),
        json!({"command": "openRemoteWindow", "args": {"id": DEVICE}}),
    ] {
        assert_eq!(plan(&Route::Local, &request(value)), Plan::Here);
    }
}

#[test]
fn a_remote_window_cannot_open_windows_or_call_other_devices() {
    let device = Route::Device(DEVICE.into());
    for value in [
        json!({"command": "openRemoteWindow", "args": {"id": DEVICE}}),
        json!({"command": "remoteCall", "args": {"id": OTHER, "request": {"command": "getStatuses"}}}),
    ] {
        assert_eq!(plan(&device, &request(value)), Plan::Refuse);
    }
}

#[test]
fn only_the_language_questions_run_on_the_viewer() {
    // A new request that runs on the viewer must be added here on purpose.
    let viewer = [
        json!({"command": "getSystemLanguage"}),
        json!({"command": "getViewer"}),
        json!({"command": "copyText", "args": {"text": "x"}}),
        json!({"command": "openLink", "args": {"url": "https://example.com/"}}),
        json!({"command": "windowReady"}),
    ];
    for value in viewer {
        assert!(request(value).runs_on_viewer());
    }
    for value in [
        json!({"command": "getPreferences"}),
        json!({"command": "setLanguage", "args": {"language": "es"}}),
        json!({"command": "setTheme", "args": {"theme": "dark"}}),
        json!({"command": "getSession"}),
        json!({"command": "getUpdateStatus"}),
        json!({"command": "checkForUpdate"}),
    ] {
        assert!(!request(value).runs_on_viewer());
    }
}

#[test]
fn only_the_main_window_can_maximize_after_setup() {
    let resize = request(json!({"command": "maximizeAfterSetup"}));
    assert!(!resize.is_read());
    assert_eq!(plan(&Route::Local, &resize), Plan::Here);
    assert_eq!(plan(&Route::Floating, &resize), Plan::Refuse);
    assert_eq!(plan(&Route::Device(DEVICE.into()), &resize), Plan::Refuse);
    let all = Origin::Remote(Permissions { granted: Level::Full.granted(), screen: true, files: Some(FilesMode::ReadWrite), peer: None });
    assert_eq!(allowed(all, &resize, &Preferences::default()), Err("localOnly"));
}

#[test]
fn only_the_window_that_painted_shows_and_no_device_can_show_one() {
    let preferences = Preferences::default();
    let ready = request(json!({"command": "windowReady"}));
    assert!(!ready.is_read());
    let all = Origin::Remote(Permissions { granted: Level::Full.granted(), screen: true, files: Some(FilesMode::ReadWrite), peer: None });
    for origin in [NONE, CONTROL, ACTIONS, all] {
        assert_eq!(allowed(origin, &ready, &preferences), Err("localOnly"));
    }
    // The panel and a window that controls a device both show themselves on this Mac.
    assert_eq!(plan(&Route::Local, &ready), Plan::Here);
    assert_eq!(plan(&Route::Device(DEVICE.into()), &ready), Plan::Here);
    // It takes no window from its data.
    assert!(serde_json::from_value::<Request>(json!({"command": "windowReady", "args": {"label": "main"}})).is_err());
}

#[test]
fn copying_is_local_only_runs_on_the_viewer_and_has_a_size_cap() {
    let preferences = Preferences::default();
    let both = Origin::Remote(Permissions { granted: Level::from_legacy(true, true, true, false).granted(), screen: false, files: None, peer: None });
    let id = "0123456789abcdef0123456789abcdef";
    for value in [
        json!({"command": "copyText", "args": {"text": "hello"}}),
        json!({"command": "shellCommand", "args": {"id": id, "copy": true}}),
        json!({"command": "actionCommandLine", "args": {"command": "ls", "copy": true}}),
    ] {
        let parsed = request(value.clone());
        assert!(!parsed.is_read(), "{value}");
        for origin in [NONE, CONTROL, ACTIONS, both] {
            assert_eq!(allowed(origin, &parsed, &preferences), Err("localOnly"), "{value}");
        }
        assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()), "{value}");
    }
    // A window that controls a device copies on the machine of the person who sits at it.
    let copy = request(json!({"command": "copyText", "args": {"text": "hello"}}));
    assert_eq!(plan(&Route::Device(DEVICE.into()), &copy), Plan::Here);
    // `copy` is optional, so the old shape still parses.
    assert!(matches!(
        request(json!({"command": "shellCommand", "args": {"id": id}})),
        Request::ShellCommand { copy: false, .. }
    ));
    assert!(crate::clipboard::write(&"a".repeat(crate::clipboard::MAX_TEXT + 1)).is_err());
}

#[test]
fn only_the_person_here_opens_a_link() {
    let preferences = Preferences::default();
    let open = request(json!({"command": "openLink", "args": {"url": "https://example.com/"}}));
    assert!(!open.is_read());
    let all = Origin::Remote(Permissions { granted: Level::Full.granted(), screen: true, files: Some(FilesMode::ReadWrite), peer: None });
    for origin in [NONE, CONTROL, ACTIONS, all] {
        assert_eq!(allowed(origin, &open, &preferences), Err("localOnly"));
    }
    assert_eq!(allowed(Origin::Local, &open, &preferences), Ok(()));
    // A window that controls a device opens the link in the browser of the person who sits at it.
    assert_eq!(plan(&Route::Device(DEVICE.into()), &open), Plan::Here);
}

#[test]
fn only_the_person_here_opens_the_release_notes_at_their_fixed_address() {
    let preferences = Preferences::default();
    let all = Origin::Remote(Permissions { granted: Level::Full.granted(), screen: true, files: Some(FilesMode::ReadWrite), peer: None });
    for command in ["openReleasesPage", "allowKeychain"] {
        let open = request(json!({"command": command}));
        for origin in [NONE, CONTROL, ACTIONS, all] {
            assert_eq!(allowed(origin, &open, &preferences), Err("localOnly"));
        }
        assert_eq!(allowed(Origin::Local, &open, &preferences), Ok(()));
    }
    assert!(crate::platform::web_page::openable(crate::updates::RELEASES_PAGE));
}

#[test]
fn only_the_person_here_chooses_betas_or_goes_back_to_stable() {
    let preferences = Preferences::default();
    let all = Origin::Remote(Permissions { granted: Level::Full.granted(), screen: true, files: Some(FilesMode::ReadWrite), peer: None });
    for channel in ["beta", "stable"] {
        let change = request(json!({"command": "setUpdateChannel", "args": {"channel": channel}}));
        assert!(!change.is_read());
        for origin in [NONE, CONTROL, ACTIONS, all] {
            assert_eq!(allowed(origin, &change, &preferences), Err("localOnly"));
        }
        assert_eq!(allowed(Origin::Local, &change, &preferences), Ok(()));
    }
    for enabled in [true, false] {
        let change = request(json!({"command": "setAutoUpdate", "args": {"enabled": enabled}}));
        assert!(!change.is_read());
        assert!(!change.runs_on_viewer());
        for origin in [NONE, CONTROL, ACTIONS, all] {
            assert_eq!(allowed(origin, &change, &preferences), Err("localOnly"));
        }
        assert_eq!(allowed(Origin::Local, &change, &preferences), Ok(()));
    }
}

#[test]
fn copied_lines_are_the_person_here_only() {
    let preferences = Preferences::default();
    for (value, read) in [
        (json!({"command": "previewProxyCommand", "args": {"id": "claude-code"}}), true),
        (json!({"command": "copyProxyCommand", "args": {"id": "claude-code"}}), false),
        (json!({"command": "getProxyCopies"}), true),
        (json!({"command": "revokeProxyCopy", "args": {"id": "0123abcd"}}), false),
    ] {
        let parsed = request(value.clone());
        assert_eq!(parsed.access(&preferences), Access::LocalOnly, "{value}");
        assert_eq!(parsed.is_read(), read, "{value}");
        assert!(!parsed.runs_on_viewer(), "{value}");
        for origin in [NONE, CONTROL, ACTIONS, FILES_WRITE] {
            assert_eq!(allowed(origin, &parsed, &preferences), Err("localOnly"), "{value}");
        }
        assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()), "{value}");
    }
    // What is kept back is data of the hub. The old form of a share is refused from the webview.
    let share = request(json!({"command": "setHubShare", "args": {"id": DEVICE, "share": {"noPassThrough": true}}}));
    assert!(matches!(share, Request::SetHubShare { share, .. } if share.no_pass_through));
    assert!(serde_json::from_value::<Request>(json!({"command": "setHubShare", "args": {"id": DEVICE, "share": {"passThrough": true}}})).is_err());
    let told = request(json!({"command": "setHubShares", "args": {"shares": {"passThrough": true}}}));
    assert!(matches!(told, Request::SetHubShares { shares } if shares.pass_through));
    assert!(serde_json::from_value::<Request>(json!({"command": "setHubShares", "args": {"shares": {"passThrough": true, "token": "x"}}})).is_err());
}

#[test]
fn checking_a_device_is_local_only_and_never_sent_by_a_device_window() {
    let preferences = Preferences::default();
    let check = request(json!({"command": "checkDevice", "args": {"id": DEVICE}}));
    assert!(!check.is_read() && !check.runs_on_viewer());
    assert_eq!(allowed(CONTROL, &check, &preferences), Err("localOnly"));
    assert_eq!(allowed(Origin::Local, &check, &preferences), Ok(()));
    assert_eq!(plan(&Route::Device(DEVICE.into()), &check), Plan::Refuse);
    assert_eq!(plan(&Route::Local, &check), Plan::Here);
}

#[test]
fn only_the_hub_chooses_what_it_shares_and_only_the_device_it_controls_hears_it() {
    let preferences = Preferences::default();
    // What this Mac shares, and the reads and checks of what reaches this device, are the person's here.
    for value in [
        json!({"command": "setHubShare", "args": {"id": DEVICE, "share": {"noPassThrough": true, "noProviders": ["p-kimi"]}}}),
        json!({"command": "getHubShares"}),
        json!({"command": "checkHubPassThrough", "args": {"hub": DEVICE}}),
    ] {
        let parsed = request(value.clone());
        assert_eq!(parsed.access(&preferences), Access::LocalOnly, "{value}");
        assert!(!parsed.runs_on_viewer(), "{value}");
        for origin in [NONE, CONTROL, ACTIONS, FILES_WRITE] {
            assert_eq!(allowed(origin, &parsed, &preferences), Err("localOnly"), "{value}");
        }
        assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()));
        assert_eq!(plan(&Route::Device(DEVICE.into()), &parsed), Plan::Refuse, "{value}");
    }
    // What the hub tells a device it controls needs Control there, and changes nothing but that data.
    let told = request(json!({"command": "setHubShares", "args": {"shares": {"passThrough": true, "passThroughOn": true, "providers": []}}}));
    assert_eq!(told.access(&preferences), Access::Capability(Capability::Hub));
    assert!(!told.is_read() && !told.runs_on_viewer());
    assert_eq!(allowed(NONE, &told, &preferences), Err("notPermitted"));
    assert_eq!(allowed(CONTROL, &told, &preferences), Ok(()));
    assert!(!told.may_be_called_remotely(), "a window never sends it through RemoteCall");
    // Unknown fields and a share list that is not text are refused at parsing.
    for bad in [
        json!({"command": "setHubShares", "args": {"shares": {"passThrough": true, "command": "rm"}}}),
        json!({"command": "setHubShare", "args": {"id": DEVICE, "share": {"passThrough": true, "port": 22}}}),
    ] {
        assert!(serde_json::from_value::<Request>(bad.clone()).is_err(), "{bad}");
    }
}

#[test]
fn checking_a_pass_through_is_a_local_read_that_a_device_window_never_sends() {
    let preferences = Preferences::default();
    for (value, again) in [
        (json!({"command": "checkPassThrough", "args": {"device": DEVICE}}), false),
        (json!({"command": "checkPassThrough", "args": {"device": DEVICE, "again": true}}), true),
    ] {
        let check = request(value);
        assert!(matches!(&check, Request::CheckPassThrough { device, again: asked } if device == DEVICE && *asked == again));
        assert!(check.is_read() && !check.runs_on_viewer());
        assert_eq!(check.access(&preferences), Access::LocalOnly);
        for origin in [NONE, CONTROL, ACTIONS, FILES_WRITE] {
            assert_eq!(allowed(origin, &check, &preferences), Err("localOnly"));
        }
        assert_eq!(allowed(Origin::Local, &check, &preferences), Ok(()));
        assert_eq!(plan(&Route::Device(DEVICE.into()), &check), Plan::Refuse);
        assert_eq!(plan(&Route::Local, &check), Plan::Here);
    }
}

#[test]
fn the_viewer_and_the_windows_are_not_something_a_remote_device_may_ask() {
    let preferences = Preferences::default();
    let both = Origin::Remote(Permissions { granted: Level::from_legacy(true, true, true, false).granted(), screen: false, files: None, peer: None });
    for value in [
        json!({"command": "getViewer"}),
        json!({"command": "openRemoteWindow", "args": {"id": DEVICE}}),
        json!({"command": "remoteCall", "args": {"id": DEVICE, "request": {"command": "getStatuses"}}}),
    ] {
        let parsed = request(value);
        assert_eq!(allowed(both, &parsed, &preferences), Err("localOnly"));
        assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()));
    }
    assert!(request(json!({"command": "getViewer"})).is_read());
}

#[test]
fn a_paired_device_with_no_permission_may_ask_who_answers() {
    let preferences = Preferences::default();
    let session = request(json!({"command": "getSession"}));
    assert_eq!(session.access(&preferences), Access::Paired);
    assert_eq!(allowed(NONE, &session, &preferences), Ok(()));
    assert_eq!(allowed(CONTROL, &session, &preferences), Ok(()));
    assert_eq!(allowed(Origin::Local, &session, &preferences), Ok(()));
    assert!(session.is_read());
    // Paired is not control: the next request of the same device is still refused.
    let status = request(json!({"command": "getStatuses"}));
    assert_eq!(allowed(NONE, &status, &preferences), Err("notPermitted"));
}

fn application_requests() -> [Value; 3] {
    [
        json!({"command": "listApplications"}),
        json!({"command": "getAppIcon", "args": {"bundleId": "com.apple.Safari"}}),
        json!({"command": "openApplication", "args": {"bundleId": "com.apple.Safari"}}),
    ]
}

#[test]
fn applications_need_their_own_permission_and_control_alone_is_refused() {
    let preferences = Preferences::default();
    let both = Origin::Remote(Permissions { granted: Level::from_legacy(true, true, true, false).granted(), screen: false, files: None, peer: None });
    for value in application_requests() {
        let parsed = request(value);
        assert_eq!(parsed.access(&preferences), Access::Capability(Capability::Applications));
        assert_eq!(allowed(NONE, &parsed, &preferences), Err("notPermitted"));
        assert_eq!(allowed(CONTROL, &parsed, &preferences), Err("notPermitted"));
        assert_eq!(allowed(ACTIONS, &parsed, &preferences), Err("notPermitted"));
        // Applications alone is enough.
        assert_eq!(allowed(APPLICATIONS, &parsed, &preferences), Ok(()));
        assert_eq!(allowed(both, &parsed, &preferences), Ok(()));
        assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()));
    }
    // And Applications does not open Control.
    let status = request(json!({"command": "getStatuses"}));
    assert_eq!(allowed(APPLICATIONS, &status, &preferences), Err("notPermitted"));
}

#[test]
fn only_opening_an_application_is_not_a_read() {
    let [list, icon, open] = application_requests().map(request);
    assert!(list.is_read() && icon.is_read() && !open.is_read());
    for parsed in [&list, &icon, &open] {
        // They run on the device that is asked, also from the window of a device.
        assert!(!parsed.runs_on_viewer());
        assert!(!parsed.is_controller_side());
        assert!(parsed.may_be_called_remotely());
    }
}

#[test]
fn the_icon_cache_and_the_pins_belong_to_the_controller() {
    let preferences = Preferences::default();
    let device = Route::Device(DEVICE.into());
    for value in [
        json!({"command": "getCachedIcon", "args": {"id": DEVICE, "bundleId": "com.apple.Safari", "version": "17.0"}}),
        json!({"command": "setPinnedApps", "args": {"id": DEVICE, "bundleIds": ["com.apple.Safari"]}}),
    ] {
        let parsed = request(value);
        assert!(parsed.is_controller_side());
        assert!(!parsed.may_be_called_remotely());
        assert_eq!(plan(&device, &parsed), Plan::Refuse);
        assert_eq!(plan(&Route::Local, &parsed), Plan::Here);
        for origin in [NONE, CONTROL, APPLICATIONS, ACTIONS] {
            assert_eq!(allowed(origin, &parsed, &preferences), Err("localOnly"));
        }
        assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()));
    }
}

#[test]
fn the_devices_view_may_call_only_a_few_requests_on_a_device() {
    for value in [
        json!({"command": "getStatuses"}),
        json!({"command": "setToolActive", "args": {"tool": "caffeinate", "active": false}}),
        json!({"command": "getSession"}),
        // Update all updates each device as the banner of its window does. The device still checks Tools.
        json!({"command": "getUpdateStatus"}),
        json!({"command": "checkForUpdate"}),
        json!({"command": "restartToUpdate"}),
    ].into_iter().chain(application_requests()) {
        assert!(request(value).may_be_called_remotely());
    }
    for value in [
        json!({"command": "getPreferences"}),
        json!({"command": "saveProxyApps", "args": {"apps": []}}),
        json!({"command": "forgetDevice", "args": {"id": DEVICE}}),
        json!({"command": "remoteCall", "args": {"id": DEVICE, "request": {"command": "getStatuses"}}}),
        json!({"command": "setAutoUpdate", "args": {"enabled": false}}),
        json!({"command": "setUpdateChannel", "args": {"channel": "beta"}}),
    ] {
        assert!(!request(value).may_be_called_remotely());
    }
}

fn read_requests() -> [Value; 2] {
    [
        json!({"command": "listActions"}),
        json!({"command": "getActionRun", "args": {"runId": "0123456789abcdef"}}),
    ]
}

fn actions_requests() -> Vec<Value> {
    let id = "0123456789abcdef0123456789abcdef";
    let mut all = read_requests().to_vec();
    all.extend([
        json!({"command": "runAction", "args": {"id": id}}),
        json!({"command": "stopActionRun", "args": {"runId": "0123456789abcdef"}}),
        json!({"command": "scheduleAction", "args": {"id": id, "schedule": {"kind": "daily", "time": "02:00"}, "notifyOnFailure": true}}),
        json!({"command": "clearSchedule", "args": {"id": id}}),
    ]);
    all
}

fn writing_requests() -> [Value; 3] {
    let id = "0123456789abcdef0123456789abcdef";
    [
        json!({"command": "createAction", "args": {"name": "x", "command": "echo hi"}}),
        json!({"command": "updateAction", "args": {"id": id, "name": "x", "command": "echo hi", "timeoutSeconds": 10}}),
        json!({"command": "deleteAction", "args": {"id": id}}),
    ]
}

#[test]
fn remote_control_is_refused_for_every_action_request() {
    let preferences = Preferences::default();
    let all = Origin::Remote(Permissions { granted: Level::from_legacy(true, true, false, false).granted(), screen: false, files: None, peer: None });
    for value in actions_requests().into_iter().chain(writing_requests()) {
        let parsed = request(value.clone());
        for origin in [NONE, CONTROL, APPLICATIONS, all] {
            assert!(allowed(origin, &parsed, &preferences).is_err(), "{value}");
        }
        assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()));
    }
}

#[test]
fn remote_actions_can_run_and_schedule_but_not_write_an_action() {
    let preferences = Preferences::default();
    for value in actions_requests() {
        let parsed = request(value.clone());
        assert_eq!(parsed.access(&preferences), Access::Capability(Capability::Actions), "{value}");
        assert_eq!(allowed(ACTIONS, &parsed, &preferences), Ok(()), "{value}");
        assert_eq!(allowed(NONE, &parsed, &preferences), Err("notPermitted"), "{value}");
    }
    for value in writing_requests() {
        let parsed = request(value.clone());
        assert_eq!(parsed.access(&preferences), Access::LocalOnly, "{value}");
        let both = Origin::Remote(Permissions { granted: Level::from_legacy(true, true, true, false).granted(), screen: false, files: None, peer: None });
        for origin in [NONE, CONTROL, ACTIONS, both] {
            assert_eq!(allowed(origin, &parsed, &preferences), Err("localOnly"), "{value}");
        }
    }
}

#[test]
fn the_action_requests_say_what_they_read_and_where_they_run() {
    for value in read_requests() {
        assert!(request(value).is_read());
    }
    for value in actions_requests().into_iter().skip(2).chain(writing_requests()) {
        assert!(!request(value).is_read());
    }
    for value in actions_requests().into_iter().chain(writing_requests()) {
        let parsed = request(value);
        // An action belongs to the device that is asked, also from the window of a device.
        assert!(!parsed.runs_on_viewer() && !parsed.is_controller_side());
        assert_eq!(plan(&Route::Device(DEVICE.into()), &parsed), Plan::Forward(DEVICE.into()));
    }
}

#[test]
fn the_devices_view_may_run_and_schedule_actions_but_not_write_them() {
    for value in actions_requests() {
        assert!(request(value).may_be_called_remotely());
    }
    for value in writing_requests() {
        assert!(!request(value).may_be_called_remotely());
    }
}

#[test]
fn turning_on_the_start_of_the_tools_at_launch_is_for_the_person_here() {
    let preferences = Preferences::default();
    let on = request(json!({"command": "setStartToolsOnLaunch", "args": {"enabled": true}}));
    let off = request(json!({"command": "setStartToolsOnLaunch", "args": {"enabled": false}}));
    let both = Origin::Remote(Permissions { granted: Level::from_legacy(true, true, true, false).granted(), screen: false, files: None, peer: None });
    for origin in [NONE, CONTROL, ACTIONS, both] {
        assert_eq!(allowed(origin, &on, &preferences), Err("localOnly"));
    }
    assert_eq!(allowed(Origin::Local, &on, &preferences), Ok(()));
    // Turning it off stays remote control.
    assert_eq!(allowed(CONTROL, &off, &preferences), Ok(()));
    assert_eq!(allowed(NONE, &off, &preferences), Err("notPermitted"));
    assert!(!on.is_read() && !off.is_read());
}

#[test]
fn pinning_tools_is_remote_control_and_not_a_read() {
    let preferences = Preferences::default();
    let pin = request(json!({"command": "setPinnedTools", "args": {"tools": ["caffeinate"]}}));
    assert_eq!(allowed(CONTROL, &pin, &preferences), Ok(()));
    assert_eq!(allowed(NONE, &pin, &preferences), Err("notPermitted"));
    assert_eq!(allowed(Origin::Local, &pin, &preferences), Ok(()));
    assert!(!pin.is_read() && !pin.runs_on_viewer());
}

#[test]
fn only_the_person_here_adds_the_proxy_to_quick_start() {
    let preferences = Preferences::default();
    let proxy_on = request(json!({"command": "setQuickStart", "args": {"tool": "proxy", "include": true}}));
    let proxy_off = request(json!({"command": "setQuickStart", "args": {"tool": "proxy", "include": false}}));
    let caffeinate_on = request(json!({"command": "setQuickStart", "args": {"tool": "caffeinate", "include": true}}));
    assert_eq!(allowed(CONTROL, &proxy_on, &preferences), Err("localOnly"));
    assert_eq!(allowed(Origin::Local, &proxy_on, &preferences), Ok(()));
    assert_eq!(allowed(CONTROL, &proxy_off, &preferences), Ok(()));
    assert_eq!(allowed(CONTROL, &caffeinate_on, &preferences), Ok(()));
}

#[test]
fn the_id_of_a_device_in_an_origin_is_exact() {
    let id = "0123456789abcdef0123456789abcdef";
    let origin = Origin::Remote(Permissions { peer: PeerId::parse(id), ..Permissions::default() });
    assert_eq!(origin.peer(), Some(id));
    assert_eq!(Origin::Local.peer(), None);
    for bad in ["", "short", &id.to_uppercase(), &format!("{id}0"), "../0123456789abcdef0123456789abcd"] {
        assert!(PeerId::parse(bad).is_none(), "{bad}");
    }
}

#[test]
fn no_shell_request_is_accepted_from_any_remote_origin() {
    let preferences = Preferences::default();
    let id = "0123456789abcdef0123456789abcdef";
    let all = Origin::Remote(Permissions { granted: Level::from_legacy(true, true, true, false).granted(), screen: false, files: None, peer: PeerId::parse(id) });
    for value in [
        json!({"command": "grantShell", "args": {"id": id, "minutes": 60}}),
        json!({"command": "grantShell", "args": {"id": id, "minutes": null}}),
        json!({"command": "revokeShell", "args": {"id": id}}),
        json!({"command": "dismissKeysWarning", "args": {"id": 1}}),
        json!({"command": "openShell", "args": {"id": id}}),
        json!({"command": "shellCommand", "args": {"id": id}}),
        json!({"command": "testActionCommand", "args": {"command": "echo hi"}}),
        json!({"command": "actionCommandLine", "args": {"command": "echo hi"}}),
    ] {
        let parsed = request(value.clone());
        for origin in [NONE, CONTROL, APPLICATIONS, ACTIONS, all] {
            assert_eq!(allowed(origin, &parsed, &preferences), Err("localOnly"), "{value}");
        }
        assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()));
        // The Devices view cannot send one through `RemoteCall` to another device either.
        assert!(!parsed.may_be_called_remotely(), "{value}");
        assert!(!parsed.is_read() && !parsed.runs_on_viewer());
    }
}

#[test]
fn screen_sharing_is_read_with_the_screen_permission_and_turned_on_only_at_the_device() {
    let preferences = Preferences::default();
    let id = "0123456789abcdef0123456789abcdef";
    let read = request(json!({"command": "getScreenSharing"}));
    let screen = Origin::Remote(Permissions { granted: Granted::of(&[Capability::Screen]), screen: true, files: None, peer: None });
    assert_eq!(read.access(&preferences), Access::Capability(Capability::Screen));
    assert_eq!(allowed(screen, &read, &preferences), Ok(()));
    // Control alone does not show the screen.
    assert_eq!(allowed(CONTROL, &read, &preferences), Err("notPermitted"));
    assert_eq!(allowed(NONE, &read, &preferences), Err("notPermitted"));
    assert_eq!(allowed(ACTIONS, &read, &preferences), Err("notPermitted"));
    assert_eq!(allowed(Origin::Local, &read, &preferences), Ok(()));
    assert!(read.is_read() && read.may_be_called_remotely() && !read.runs_on_viewer());
    // The Devices view asks the other device, and a window of a device forwards it.
    assert_eq!(plan(&Route::Device(id.to_owned()), &read), Plan::Forward(id.to_owned()));
    for value in [
        json!({"command": "enableScreenSharing"}),
        json!({"command": "disableScreenSharing"}),
        json!({"command": "openScreenSharingSettings"}),
        json!({"command": "openScreen", "args": {"id": id}}),
    ] {
        let parsed = request(value.clone());
        assert!(!parsed.may_be_called_remotely() && !parsed.is_read(), "{value}");
    }
    // Opening a screen is the person at the main window, for a device that this one controls.
    let open = request(json!({"command": "openScreen", "args": {"id": id}}));
    assert_eq!(plan(&Route::Device(id.to_owned()), &open), Plan::Refuse);
    assert_eq!(plan(&Route::Local, &open), Plan::Here);
    let enable = request(json!({"command": "enableScreenSharing"}));
    assert_eq!(plan(&Route::Device(id.to_owned()), &enable), Plan::Forward(id.to_owned()));
}

#[test]
fn using_an_application_is_read_with_its_capability_and_opened_only_at_the_main_window() {
    let preferences = Preferences::default();
    let id = "0123456789abcdef0123456789abcdef";
    let read = request(json!({"command": "getAppMirrorStatus"}));
    let use_applications = Origin::Remote(Permissions { granted: Granted::of(&[Capability::UseApplications]), screen: false, files: None, peer: None });
    assert_eq!(read.access(&preferences), Access::Capability(Capability::UseApplications));
    assert_eq!(allowed(use_applications, &read, &preferences), Ok(()));
    // Opening applications is another capability, and Control alone shows nothing.
    assert_eq!(allowed(Origin::Remote(Permissions { granted: Granted::of(&[Capability::Applications]), screen: false, files: None, peer: None }), &read, &preferences), Err("notPermitted"));
    assert_eq!(allowed(CONTROL, &read, &preferences), Err("notPermitted"));
    assert_eq!(allowed(NONE, &read, &preferences), Err("notPermitted"));
    assert!(read.is_read() && read.may_be_called_remotely() && !read.runs_on_viewer());
    assert_eq!(plan(&Route::Device(id.to_owned()), &read), Plan::Forward(id.to_owned()));
    // Asking macOS for a permission is the person at that device.
    let ask = request(json!({"command": "requestAppMirrorAccess", "args": {"permission": "accessibility"}}));
    assert!(!ask.is_read() && !ask.may_be_called_remotely() && !ask.runs_on_viewer());
    assert_eq!(plan(&Route::Device(id.to_owned()), &ask), Plan::Forward(id.to_owned()));
    assert_eq!(plan(&Route::Local, &ask), Plan::Here);
    assert!(serde_json::from_value::<Request>(json!({"command": "requestAppMirrorAccess", "args": {"permission": "camera"}})).is_err());
    // Nor does another device learn or change what macOS keeps of old displays.
    let (count, forget) = (request(json!({"command": "getOldDisplays"})), request(json!({"command": "forgetOldDisplays"})));
    assert!(count.is_read() && !forget.is_read());
    assert!([&count, &forget].iter().all(|asked| !asked.may_be_called_remotely() && asked.access(&preferences) == Access::LocalOnly));
    // Showing, listing and ending a window is the main window of the device that controls, never a window of another.
    for value in [
        json!({"command": "useApplication", "args": {"id": id, "bundleId": "com.apple.TextEdit"}}),
        json!({"command": "getAppMirrors"}),
        json!({"command": "endAppMirror", "args": {"id": id, "bundleId": "com.apple.TextEdit"}}),
    ] {
        let parsed = request(value.clone());
        assert!(!parsed.may_be_called_remotely() && !parsed.runs_on_viewer(), "{value}");
        assert_eq!(plan(&Route::Device(id.to_owned()), &parsed), Plan::Refuse, "{value}");
        assert_eq!(plan(&Route::Local, &parsed), Plan::Here, "{value}");
        assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()));
    }
    assert!(request(json!({"command": "getAppMirrors"})).is_read() && !request(json!({"command": "useApplication", "args": {"id": id, "bundleId": "a"}})).is_read());
}

#[test]
fn quick_start_of_applications_and_smoothness_are_the_choice_of_the_person_at_the_device() {
    let preferences = Preferences::default();
    let id = "0123456789abcdef0123456789abcdef";
    // The marks are read and set at the main window only, never by a device and never from another device's window.
    for value in [
        json!({"command": "getAppMirrorQuickStart"}),
        json!({"command": "setAppMirrorQuickStart", "args": {"id": id, "bundleId": "com.apple.TextEdit", "on": false}}),
    ] {
        let parsed = request(value.clone());
        assert!(!parsed.may_be_called_remotely() && !parsed.runs_on_viewer(), "{value}");
        assert_eq!(plan(&Route::Device(id.to_owned()), &parsed), Plan::Refuse, "{value}");
        assert_eq!(plan(&Route::Local, &parsed), Plan::Here, "{value}");
    }
    assert!(request(json!({"command": "getAppMirrorQuickStart"})).is_read());
    assert!(!request(json!({"command": "setAppMirrorQuickStart", "args": {"id": id, "bundleId": "a", "on": true}})).is_read());
    // Smoothness is read by a device with Use applications, and set by the person here alone, whatever it holds.
    let read = request(json!({"command": "getSmoothMirror"}));
    let set = request(json!({"command": "setSmoothMirror", "args": {"on": true}}));
    assert!(read.is_read() && read.may_be_called_remotely() && !read.runs_on_viewer());
    assert!(!set.is_read() && !set.may_be_called_remotely() && !set.runs_on_viewer());
    let full = Origin::Remote(Permissions { granted: Level::Full.granted(), screen: false, files: None, peer: None });
    assert_eq!(allowed(full, &read, &preferences), Ok(()));
    assert_eq!(allowed(full, &set, &preferences), Err("localOnly"));
    assert_eq!(allowed(Origin::Local, &set, &preferences), Ok(()));
    assert!(serde_json::from_value::<Request>(json!({"command": "setSmoothMirror", "args": {"on": "yes"}})).is_err());

    let auto_close = request(json!({"command": "setMirrorAutoClose", "args": {"mode": "after30m"}}));
    assert!(!auto_close.is_read() && !auto_close.may_be_called_remotely() && !auto_close.runs_on_viewer());
    assert_eq!(allowed(full, &auto_close, &preferences), Err("localOnly"));
    assert_eq!(allowed(Origin::Local, &auto_close, &preferences), Ok(()));
    assert!(serde_json::from_value::<Request>(json!({"command": "setMirrorAutoClose", "args": {"mode": "5m"}})).is_err());
}

#[test]
fn a_window_that_controls_a_device_cannot_open_a_shell_and_a_grant_goes_to_that_device_to_be_refused() {
    let id = "0123456789abcdef0123456789abcdef";
    let route = Route::Device(id.to_owned());
    assert_eq!(plan(&route, &request(json!({"command": "openShell", "args": {"id": id}}))), Plan::Refuse);
    assert_eq!(plan(&route, &request(json!({"command": "shellCommand", "args": {"id": id}}))), Plan::Refuse);
    // Testing an action command runs on the Mac of the person at the main window, so a window of a device never sends it.
    for value in [
        json!({"command": "testActionCommand", "args": {"command": "ls"}}),
        json!({"command": "actionCommandLine", "args": {"command": "ls"}}),
    ] {
        assert_eq!(plan(&route, &request(value.clone())), Plan::Refuse);
        assert_eq!(plan(&Route::Local, &request(value)), Plan::Here);
    }
    // A grant from such a window is not run here. It goes to the device, which answers `localOnly`.
    let grant = request(json!({"command": "grantShell", "args": {"id": id, "minutes": 5}}));
    assert_eq!(plan(&route, &grant), Plan::Forward(id.to_owned()));
    assert_eq!(plan(&Route::Local, &grant), Plan::Here);
    assert_eq!(plan(&Route::Local, &request(json!({"command": "openShell", "args": {"id": id}}))), Plan::Here);
    // A label that is not a controlled device gets nothing.
    assert_eq!(Route::of_window("remote-0123", |_| true), Err("notPermitted"));
    assert_eq!(Route::of_window("other", |_| true), Err("notPermitted"));
}

/// Every files request, with its access.
fn files_requests() -> Vec<(Value, Access)> {
    let (root, path) = ("r", "docs");
    let read = Access::Files { write: false };
    let write = Access::Files { write: true };
    vec![
        (json!({"command": "getFileShare"}), Access::Paired),
        (json!({"command": "listFiles", "args": {"root": root, "path": path}}), read),
        (json!({"command": "statFile", "args": {"root": root, "path": path}}), read),
        (json!({"command": "readFileChunk", "args": {"root": root, "path": path, "offset": 0, "length": 10}}), read),
        (json!({"command": "beginUpload", "args": {"root": root, "path": path, "name": "n", "size": 1}}), write),
        (json!({"command": "writeFileChunk", "args": {"uploadId": "x", "offset": 0, "data": "AA=="}}), write),
        (json!({"command": "finishUpload", "args": {"uploadId": "x"}}), write),
        (json!({"command": "cancelUpload", "args": {"uploadId": "x"}}), write),
        (json!({"command": "makeFolder", "args": {"root": root, "path": path, "name": "n"}}), write),
        (json!({"command": "deleteEntry", "args": {"root": root, "path": path, "recursive": false}}), write),
        (json!({"command": "renameEntry", "args": {"root": root, "path": path, "name": "n"}}), write),
    ]
}

#[test]
fn each_files_request_declares_its_access_and_only_a_matching_grant_passes() {
    let preferences = Preferences::default();
    let both = Origin::Remote(Permissions { granted: Level::from_legacy(true, true, true, false).granted(), screen: false, files: None, peer: None });
    for (value, access) in files_requests() {
        let parsed = request(value.clone());
        assert_eq!(parsed.access(&preferences), access, "{value}");
        // The person here may always ask. Nothing the other permissions give reaches files.
        assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()), "{value}");
        let expected = |origin: Origin| match (access, origin) {
            (Access::Paired, _) => Ok(()),
            (Access::Files { write: false }, Origin::Remote(Permissions { files: Some(_), .. })) => Ok(()),
            (Access::Files { write: true }, Origin::Remote(Permissions { files: Some(FilesMode::ReadWrite), .. })) => Ok(()),
            _ => Err("notPermitted"),
        };
        for origin in [NONE, CONTROL, APPLICATIONS, ACTIONS, both, FILES_READ, FILES_WRITE] {
            assert_eq!(allowed(origin, &parsed, &preferences), expected(origin), "{value}");
        }
    }
    // Spelled out for the two grants.
    let write = request(json!({"command": "deleteEntry", "args": {"root": "r", "path": "p", "recursive": true}}));
    assert_eq!(allowed(FILES_READ, &write, &preferences), Err("notPermitted"));
    assert_eq!(allowed(FILES_WRITE, &write, &preferences), Ok(()));
    let read = request(json!({"command": "listFiles", "args": {"root": "r", "path": ""}}));
    assert_eq!(allowed(FILES_READ, &read, &preferences), Ok(()));
    assert_eq!(allowed(NONE, &read, &preferences), Err("notPermitted"));
    // Files do not give Control, Applications, or Actions.
    for value in [json!({"command": "getStatuses"}), json!({"command": "listApplications"}), json!({"command": "listActions"})] {
        assert_eq!(allowed(FILES_WRITE, &request(value.clone()), &preferences), Err("notPermitted"), "{value}");
    }
}

#[test]
fn granting_files_and_the_helpers_of_the_person_are_local_only_and_never_sent_to_a_device() {
    let preferences = Preferences::default();
    let id = "0123456789abcdef0123456789abcdef";
    let both = Origin::Remote(Permissions { granted: Level::from_legacy(true, true, true, false).granted(), screen: false, files: Some(FilesMode::ReadWrite), peer: None });
    let local_only = [
        json!({"command": "grantFiles", "args": {"id": id, "scope": "folders", "folders": ["~/Lazy Worker"], "mode": "read", "minutes": 60}}),
        json!({"command": "grantFiles", "args": {"id": id, "scope": "disk", "folders": [], "mode": "readWrite", "minutes": null}}),
        json!({"command": "revokeFiles", "args": {"id": id}}),
        json!({"command": "pickFiles"}),
        json!({"command": "pickFolder"}),
        json!({"command": "pickSaveFile", "args": {"name": "a.txt"}}),
        json!({"command": "queueUpload", "args": {"id": id, "root": "r", "path": "", "files": ["/tmp/a"]}}),
        json!({"command": "queueDownload", "args": {"id": id, "root": "r", "paths": ["a"], "destination": "/tmp/a"}}),
        json!({"command": "getTransfers"}),
        json!({"command": "stopTransfer", "args": {"id": 1}}),
        json!({"command": "clearTransfers"}),
    ];
    for value in local_only {
        let parsed = request(value.clone());
        for origin in [NONE, CONTROL, FILES_WRITE, both] {
            assert_eq!(allowed(origin, &parsed, &preferences), Err("localOnly"), "{value}");
        }
        assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()), "{value}");
        assert!(!parsed.may_be_called_remotely(), "{value}");
    }
    // A window that controls a device never sends the pickers or the transfers, and forwards the grant to be refused there.
    let device = Route::Device(DEVICE.into());
    for value in [
        json!({"command": "pickFiles"}),
        json!({"command": "queueUpload", "args": {"id": id, "root": "r", "path": "", "files": []}}),
        json!({"command": "getTransfers"}),
    ] {
        assert_eq!(plan(&device, &request(value.clone())), Plan::Refuse, "{value}");
    }
    let grant = request(json!({"command": "grantFiles", "args": {"id": id, "scope": "disk", "folders": [], "mode": "read", "minutes": 5}}));
    assert_eq!(plan(&device, &grant), Plan::Forward(DEVICE.into()));
    // The Devices view may send the few that the explorer needs, and not the chunks, which the transfers send themselves.
    for (value, _) in files_requests() {
        let parsed = request(value.clone());
        let name = value["command"].as_str().unwrap();
        let listed = ["getFileShare", "listFiles", "statFile", "makeFolder", "deleteEntry", "renameEntry"].contains(&name);
        assert_eq!(parsed.may_be_called_remotely(), listed, "{name}");
        assert!(!parsed.runs_on_viewer() && !parsed.is_controller_side(), "{name}");
    }
    // Reads are not logged when they work, and neither is a chunk. An upload or a delete always is.
    let reads: Vec<_> = files_requests().into_iter().filter(|(value, _)| request(value.clone()).is_read()).map(|(value, _)| value["command"].as_str().unwrap().to_owned()).collect();
    assert_eq!(reads, ["getFileShare", "listFiles", "statFile", "readFileChunk"]);
    let chunks: Vec<_> = files_requests().into_iter().filter(|(value, _)| request(value.clone()).is_file_chunk()).map(|(value, _)| value["command"].as_str().unwrap().to_owned()).collect();
    assert_eq!(chunks, ["readFileChunk", "writeFileChunk"]);
}


fn provider_server() -> Value {
    json!({
        "id": "p-kimi", "template": "kimi", "name": "Kimi", "icon": "kimi",
        "anthropicUrl": "https://api.moonshot.ai/anthropic", "responsesUrl": "https://api.moonshot.ai/v1",
        "models": {"opus": "kimi-k3", "sonnet": "kimi-k3", "haiku": "kimi-k3", "codex": "kimi-k3"},
        "port": 8901, "quickStart": false, "keyHeader": "bearer",
        "extraHeaders": [{"name": "X-Workspace", "value": "ws-secret"}],
        "extraEnv": [{"name": "API_TIMEOUT_MS", "value": "600000"}],
    })
}

/// Every provider request with the access it needs and whether it only reads.
fn provider_requests() -> Vec<(Value, Access, bool)> {
    vec![
        (json!({"command": "getProviderTemplates"}), Access::Capability(Capability::Providers), true),
        (json!({"command": "getProviderServers"}), Access::Capability(Capability::Providers), true),
        (json!({"command": "suggestProviderPort"}), Access::LocalOnly, true),
        (json!({"command": "saveProviderServer", "args": {"server": provider_server()}}), Access::LocalOnly, false),
        (json!({"command": "deleteProviderServer", "args": {"id": "p-kimi"}}), Access::LocalOnly, false),
        (json!({"command": "setProviderKey", "args": {"id": "p-kimi", "key": "sk-1"}}), Access::LocalOnly, false),
        (json!({"command": "hasProviderKey", "args": {"id": "p-kimi"}}), Access::LocalOnly, true),
        (json!({"command": "deleteProviderKey", "args": {"id": "p-kimi"}}), Access::LocalOnly, false),
        (json!({"command": "testProvider", "args": {"server": provider_server(), "key": "sk-1"}}), Access::LocalOnly, false),
        (json!({"command": "testProvider", "args": {"server": provider_server()}}), Access::LocalOnly, false),
        (json!({"command": "getProviderLog"}), Access::LocalOnly, true),
        (json!({"command": "launchWithProvider", "args": {"id": "claude-code"}}), Access::LocalOnly, false),
        (json!({"command": "launchWithProvider", "args": {"id": "codex-code", "model": "kimi-k3"}}), Access::LocalOnly, false),
    ]
}

#[test]
fn every_provider_request_declares_its_access_and_only_reads_of_what_exists_are_remote() {
    let preferences = Preferences::default();
    let everything = Origin::Remote(Permissions { granted: Level::Full.granted(), screen: true, files: Some(FilesMode::ReadWrite), peer: None });
    for (value, access, read) in provider_requests() {
        let parsed = request(value.clone());
        assert_eq!(parsed.access(&preferences), access, "{value}");
        assert_eq!(parsed.is_read(), read, "{value}");
        assert!(!parsed.runs_on_viewer(), "{value}");
        assert!(!parsed.may_be_called_remotely(), "{value}");
        assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()));
        let remote = allowed(everything, &parsed, &preferences);
        match access {
            Access::LocalOnly => assert_eq!(remote, Err("localOnly"), "{value}"),
            _ => {
                assert_eq!(remote, Ok(()), "{value}");
                assert_eq!(allowed(NONE, &parsed, &preferences), Err("notPermitted"), "{value}");
            }
        }
        // A window that controls a device sends it there, where the device checks it.
        assert_eq!(plan(&Route::Device("d".into()), &parsed), Plan::Forward("d".into()));
    }
}

#[test]
fn any_paired_device_may_ask_which_provider_servers_a_device_has() {
    let preferences = Preferences::default();
    // The answer says what each server is and gives models only for what the grant covers, so pairing is enough to ask.
    let shared = request(json!({"command": "getSharedProviders"}));
    assert_eq!(shared.access(&preferences), Access::Paired);
    assert!(shared.is_read() && !shared.runs_on_viewer() && shared.may_be_called_remotely());
    assert_eq!(allowed(NONE, &shared, &preferences), Ok(()));
    assert_eq!(plan(&Route::Device("d".into()), &shared), Plan::Forward("d".into()));
}

#[test]
fn a_paired_device_may_ask_for_the_tailnet_address_and_the_devices_view_never_does() {
    let preferences = Preferences::default();
    // The controller asks it natively, never through `RemoteCall`, and it changes nothing.
    let asked = request(json!({"command": "getTailnetAddress"}));
    assert_eq!(asked.access(&preferences), Access::Paired);
    assert!(asked.is_read() && !asked.runs_on_viewer() && !asked.may_be_called_remotely());
    assert_eq!(allowed(NONE, &asked, &preferences), Ok(()));
}

#[test]
fn only_a_device_with_control_lists_the_models_of_a_server() {
    let preferences = Preferences::default();
    let parsed = request(json!({"command": "listProviderModels", "args": {"id": "p-kimi"}}));
    assert_eq!(parsed.access(&preferences), Access::Capability(Capability::Providers));
    assert!(parsed.is_read() && !parsed.runs_on_viewer() && parsed.may_be_called_remotely());
    assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()));
    assert_eq!(allowed(CONTROL, &parsed, &preferences), Ok(()));
    assert_eq!(allowed(NONE, &parsed, &preferences), Err("notPermitted"));
    assert_eq!(plan(&Route::Device("d".into()), &parsed), Plan::Forward("d".into()));
}

#[test]
fn a_provider_request_that_reads_a_key_there_waits_longer_for_the_person_there() {
    // The device may read its key first, and the Keychain may ask the person there.
    assert!(request(json!({"command": "listProviderModels", "args": {"id": "p-kimi"}})).may_wait_for_person());
    assert!(request(json!({"command": "setProviderActive", "args": {"id": "p-kimi", "active": true}})).may_wait_for_person());
    assert!(!request(json!({"command": "getSharedProviders"})).may_wait_for_person());
}

#[test]
fn a_device_with_control_turns_a_gateway_on_or_off_and_leaves_a_security_event() {
    let preferences = Preferences::default();
    for active in [true, false] {
        let parsed = request(json!({"command": "setProviderActive", "args": {"id": "p-kimi", "active": active}}));
        assert_eq!(parsed.access(&preferences), Access::Capability(Capability::Providers));
        assert!(!parsed.is_read() && !parsed.runs_on_viewer() && parsed.may_be_called_remotely());
        assert_eq!(allowed(Origin::Local, &parsed, &preferences), Ok(()));
        assert_eq!(allowed(CONTROL, &parsed, &preferences), Ok(()));
        // Pairing alone, or every other permission, is not enough.
        assert_eq!(allowed(NONE, &parsed, &preferences), Err("notPermitted"));
        let others = Origin::Remote(Permissions { granted: Granted::of(&[Capability::Applications, Capability::Actions, Capability::Mailbox]), screen: true, files: Some(FilesMode::ReadWrite), peer: None });
        assert_eq!(allowed(others, &parsed, &preferences), Err("notPermitted"));
        assert_eq!(plan(&Route::Device("d".into()), &parsed), Plan::Forward("d".into()));
    }
    // The event goes to the security file, with the server and the outcome, and a flood of it is counted.
    let dir = crate::test_support::temp_root().join(format!("lw-gateway-event-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let log = crate::remote::log::Log::open(dir.join("log.jsonl")).unwrap();
    log.append(&gateway_event("peer-a", "p-kimi", true, "ok")).unwrap();
    log.append(&gateway_event("peer-a", "p-kimi", false, "ok")).unwrap();
    log.append(&gateway_event("peer-a", "p-kimi", true, "providerPortTaken")).unwrap();
    for _ in 0..500 {
        log.append(&gateway_event("peer-a", "p-kimi", true, "ok")).unwrap();
    }
    let entries = log.read();
    let events: Vec<_> = entries.iter().filter(|entry| entry.request.starts_with("providerGateway")).collect();
    assert!(events.iter().all(|entry| entry.peer.as_deref() == Some("peer-a") && entry.detail.as_deref() == Some("p-kimi")));
    assert!(events.iter().any(|entry| entry.request == "providerGatewayOff" && entry.outcome == "ok"));
    assert!(events.iter().any(|entry| entry.request == "providerGatewayOn" && entry.outcome == "providerPortTaken"));
    assert!(events.iter().any(|entry| entry.request == "providerGatewayOn" && entry.outcome == "ok" && entry.count == 501));
    let security = std::fs::read_to_string(dir.join("log.security.jsonl")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(security.contains("providerGatewayOff") && security.contains("providerPortTaken"), "{security}");
}

#[test]
fn a_remote_read_of_the_preferences_shows_what_a_provider_server_is_and_nothing_it_holds() {
    let mut preferences = Preferences::default();
    preferences.providers = vec![serde_json::from_value(provider_server()).unwrap()];
    let remote = preferences_view(&preferences, CONTROL).unwrap();
    assert_eq!(
        remote["providers"],
        json!([{"id": "p-kimi", "name": "Kimi", "template": "kimi", "icon": "kimi", "port": 8901}])
    );
    for hidden in ["moonshot", "ws-secret", "X-Workspace", "API_TIMEOUT_MS", "kimi-k3"] {
        assert!(!remote.to_string().contains(hidden), "{hidden}");
    }
    let local = preferences_view(&preferences, Origin::Local).unwrap();
    assert_eq!(local["providers"][0]["extraHeaders"][0]["value"], "ws-secret");
}

#[test]
fn whiteboard_windows_are_local_only_and_confined_to_their_allowlist() {
    let preferences = Preferences::default();
    let full = Origin::Remote(Permissions { granted: Level::Full.granted(), ..Permissions::default() });
    let wb_commands = [
        json!({"command": "getWhiteboardState"}),
        json!({"command": "startWhiteboardScreen"}),
        json!({"command": "openWhiteboardBoard", "args": {"floating": true}}),
        json!({"command": "switchWhiteboardSurface", "args": {"surface": "board"}}),
        json!({"command": "toggleWhiteboardBoardExpanded"}),
        json!({"command": "setWhiteboardScreenMode", "args": {"mode": "interact"}}),
        json!({"command": "toggleWhiteboardContentHidden"}),
        json!({"command": "toggleWhiteboardToolbarHidden"}),
        json!({"command": "beginWhiteboardRegion"}),
        json!({"command": "confirmWhiteboardRegion", "args": {"rect": {"x": 10, "y": 20, "width": 300, "height": 200}}}),
        json!({"command": "cancelWhiteboardRegion"}),
        json!({"command": "setWhiteboardScopeFull"}),
        json!({"command": "setWhiteboardStrokeActive", "args": {"owner": null}}),
        json!({"command": "setWhiteboardDisplayMarks", "args": {"displayId": "display-1", "hasMarks": true}}),
        json!({"command": "reassignWhiteboardDisplay", "args": {"fromDisplay": "display-2", "toDisplay": "display-1"}}),
        json!({"command": "finishWhiteboardScreen"}),
        json!({"command": "finishWhiteboardAll"}),
        json!({"command": "listWhiteboardLibrary", "args": {"automatic": true}}),
        json!({"command": "searchWhiteboardTitles", "args": {"query": "demo"}}),
        json!({"command": "createWhiteboardFolder", "args": {"name": "Work"}}),
        json!({"command": "moveWhiteboardFolder", "args": {"id": "0123456789abcdef0123456789abcdef", "parentId": null}}),
        json!({"command": "renameWhiteboardFolder", "args": {"id": "0123456789abcdef0123456789abcdef", "name": "Renamed"}}),
        json!({"command": "deleteWhiteboardFolder", "args": {"id": "0123456789abcdef0123456789abcdef"}}),
        json!({"command": "createWhiteboardBoard", "args": {"title": "Untitled"}}),
        json!({"command": "openWhiteboardBoardRecord", "args": {"id": "0123456789abcdef0123456789abcdef"}}),
        json!({"command": "saveWhiteboardBoard", "args": {"id": "0123456789abcdef0123456789abcdef", "document": {"objects": []}}}),
        json!({"command": "updateWhiteboardBoardMeta", "args": {"id": "0123456789abcdef0123456789abcdef", "favorite": true}}),
        json!({"command": "deleteWhiteboardBoard", "args": {"id": "0123456789abcdef0123456789abcdef"}}),
        json!({"command": "storeWhiteboardAsset", "args": {"dataBase64": ""}}),
        json!({"command": "importWhiteboardFile", "args": {"dataBase64": ""}}),
        json!({"command": "storeWhiteboardScreenAsset", "args": {"dataBase64": ""}}),
        json!({"command": "recognizeWhiteboardInk", "args": {"width":1, "height":1, "pixelsBase64":"AA=="}}),
        json!({"command": "shareWhiteboardImage", "args": {"pngBase64": ""}}),
        json!({"command": "copyWhiteboardImage", "args": {"pngBase64": ""}}),
        json!({"command": "captureWhiteboardScreen", "args": {}}),
        json!({"command": "saveWhiteboardPng", "args": {"pngBase64": "", "suggestedName": "capture"}}),
        json!({"command": "saveWhiteboardExportFile", "args": {"id": "0123456789abcdef0123456789abcdef", "suggestedName": "board"}}),
        json!({"command": "requestWhiteboardScreenCapture", "args": {"scope": "whole"}}),
        json!({"command": "requestWhiteboardScreenAction", "args": {"action": "undo"}}),
        json!({"command": "setWhiteboardOverlayUi", "args": {"canUndo": true, "canRedo": false, "narrationActive": false}}),
        json!({"command": "resizeWhiteboardControls", "args": {"width": 820, "height": 46}}),
        json!({"command": "setWhiteboardCtrlHints", "args": {"active": true}}),
        json!({"command": "getWhiteboardStatus"}),
        json!({"command": "setWhiteboardShortcut", "args": {"shortcut": {"enabled": true, "alt": true, "cmd": false, "ctrl": false, "shift": true, "key": "d"}}}),
        json!({"command": "saveWhiteboardPreview", "args": {"id": "0123456789abcdef0123456789abcdef", "pngBase64": ""}}),
    ];

    // A request added later has to join this list, or the tests of the two windows below.
    let tested: std::collections::BTreeSet<String> = wb_commands.iter().map(|value| value["command"].as_str().unwrap().to_owned())
        .chain(["replyWhiteboardQuit", "readWhiteboardGallery", "writeWhiteboardGallery", "fetchWhiteboardImage"].map(str::to_owned))
        .collect();
    let declared: std::collections::BTreeSet<String> = include_str!("request.rs").lines()
        .map(|line| line.trim_start().split(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or_default())
        .filter(|name| name.contains("Whiteboard") && name.starts_with(|c: char| c.is_ascii_uppercase()))
        .map(|name| name[..1].to_ascii_lowercase() + &name[1..])
        .collect();
    assert_eq!(tested, declared);

    assert_eq!(Route::of_window("whiteboard-board", |_| false), Ok(Route::WhiteboardBoard));
    for label in ["whiteboard-controls", "whiteboard-overlay-display-1"] {
        assert_eq!(Route::of_window(label, |_| false), Ok(Route::WhiteboardScreen), "{label}");
    }
    assert_eq!(Route::of_window("whiteboard-overlay-../bad", |_| false), Err("notPermitted"));

    for value in wb_commands {
        let parsed = request(value.clone());
        assert_eq!(parsed.access(&preferences), Access::LocalOnly, "{value}");
        assert!(!parsed.runs_on_viewer(), "{value}");
        assert_eq!(authorize(full, &parsed, &preferences), Err("localOnly"), "{value}");
        assert_eq!(authorize(Origin::Local, &parsed, &preferences), Ok(()), "{value}");
        assert_eq!(plan(&Route::Local, &parsed), Plan::Here, "{value}");
        assert_eq!(plan(&Route::Device(DEVICE.into()), &parsed), Plan::Refuse, "{value}");
        assert_eq!(plan(&Route::Floating, &parsed), Plan::Refuse, "{value}");
    }

    // Ephemeral Screen overlays and Controls strips must NEVER read, mutate, delete, or export the encrypted library.
    for library_cmd in [
        json!({"command": "listWhiteboardLibrary", "args": {"automatic": false}}),
        json!({"command": "deleteWhiteboardBoard", "args": {"id": "0123456789abcdef0123456789abcdef"}}),
        json!({"command": "saveWhiteboardExportFile", "args": {"id": "0123456789abcdef0123456789abcdef", "suggestedName": "x"}}),
    ] {
        assert_eq!(plan(&Route::WhiteboardBoard, &request(library_cmd.clone())), Plan::Here, "{library_cmd}");
        assert_eq!(plan(&Route::WhiteboardScreen, &request(library_cmd.clone())), Plan::Refuse, "{library_cmd}");
    }

    // The camera may ask for Screen Recording. No other permission, and nothing from the Board window.
    for (command, name, allowed, refused) in [
        ("requestAppMirrorAccess", "permission", "screenRecording", "accessibility"),
        ("openMeetingPrivacySettings", "permission", "screenRecording", "microphone"),
    ] {
        let ask = |value: &str| request(json!({"command": command, "args": {name: value}}));
        assert_eq!(plan(&Route::WhiteboardScreen, &ask(allowed)), Plan::Here, "{command}");
        assert_eq!(plan(&Route::WhiteboardScreen, &ask(refused)), Plan::Refuse, "{command}");
        assert_eq!(plan(&Route::WhiteboardBoard, &ask(allowed)), Plan::Refuse, "{command}");
    }

    // Whiteboard windows must never reach Meetings, Shell, Files, or other feature commands.
    for forbidden in [
        json!({"command": "getMeetingsState"}),
        json!({"command": "listMeetings", "args": {"filter": {}}}),
        json!({"command": "openShell", "args": {"id": DEVICE}}),
        json!({"command": "listFiles", "args": {"root": "r", "path": ""}}),
        json!({"command": "getDevices"}),
    ] {
        assert_eq!(plan(&Route::WhiteboardBoard, &request(forbidden.clone())), Plan::Refuse, "{forbidden}");
        assert_eq!(plan(&Route::WhiteboardScreen, &request(forbidden.clone())), Plan::Refuse, "{forbidden}");
    }
}

#[test]
fn whiteboard_gallery_and_quit_reply_are_exclusive_to_the_board_window() {
    let preferences = Preferences::default();
    let full = Origin::Remote(Permissions { granted: Level::Full.granted(), ..Permissions::default() });
    for (command, read) in [
        (json!({"command": "replyWhiteboardQuit", "args": {"serial": 1, "saved": true}}), false),
        (json!({"command": "readWhiteboardGallery"}), true),
        (json!({"command": "writeWhiteboardGallery", "args": {"json": "{}"}}), false),
    ] {
        let parsed = request(command);
        assert_eq!(parsed.access(&preferences), Access::LocalOnly);
        assert_eq!(parsed.is_read(), read);
        assert!(!parsed.runs_on_viewer());
        assert!(!parsed.may_be_called_remotely());
        assert_eq!(authorize(full, &parsed, &preferences), Err("localOnly"));
        assert_eq!(plan(&Route::WhiteboardBoard, &parsed), Plan::Here);
        for route in [
            Route::Local, Route::WhiteboardScreen, Route::Launcher, Route::Floating,
            Route::FloatingMenu, Route::Preview, Route::Device(DEVICE.into()),
        ] {
            assert_eq!(plan(&route, &parsed), Plan::Refuse, "{route:?}");
        }
    }
}

#[test]
fn whiteboard_image_fetch_is_local_and_limited_to_whiteboard_surfaces() {
    let parsed = request(json!({"command":"fetchWhiteboardImage","args":{"url":"https://example.org/picture.png"}}));
    assert_eq!(parsed.access(&Preferences::default()), Access::LocalOnly);
    assert!(parsed.is_read());
    assert!(!parsed.runs_on_viewer());
    assert!(!parsed.may_be_called_remotely());
    assert_eq!(plan(&Route::WhiteboardBoard, &parsed), Plan::Here);
    assert_eq!(plan(&Route::WhiteboardScreen, &parsed), Plan::Here);
    for route in [Route::Local, Route::Launcher, Route::Device(DEVICE.into()), Route::Floating, Route::Preview] {
        assert_eq!(plan(&route, &parsed), Plan::Refuse);
    }
}
