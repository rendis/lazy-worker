//! Access boundaries, window routing, and request execution planning.

use super::Request;
use crate::{
    capabilities::{Capability, Granted},
    devices::FilesMode,
    meetings,
    whiteboard,
};

/// What a request needs from its origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Access {
    /// What a module lets a device do here, as its level grants it (`capabilities`).
    Capability(Capability),
    /// Settings that store a command, an address list, or a permission, and system prompts.
    LocalOnly,
    /// Needs only that the caller is a paired device. It reads nothing that a device did not already
    /// agree to share, and it changes nothing.
    Paired,
    /// Reaches the files that the person at this device shared with the caller. A request that
    /// `write`s also needs the grant to allow writing.
    Files { write: bool },
}

/// The version of the request set that two devices speak. A window that controls a device
/// whose number differs offers to update it.
pub const PROTOCOL: u32 = 1;

/// What a remote device may do. Nothing by default.
#[derive(Clone, Copy, Debug, Default)]
pub struct Permissions {
    /// The capabilities that the level of the device grants now.
    pub granted: Granted,
    /// Whether the device may see the Screen Sharing state and open the screen.
    pub screen: bool,
    /// What the files grant of the device allows right now, or nothing while it has none.
    pub files: Option<FilesMode>,
    /// The device that sent the request. A request that belongs to one device, such as a run, uses it.
    pub peer: Option<PeerId>,
}

/// The id of a paired device: 32 lowercase hexadecimal characters, kept by value so an origin stays `Copy`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeerId([u8; 32]);

impl PeerId {
    pub fn parse(text: &str) -> Option<Self> {
        let bytes: [u8; 32] = text.as_bytes().try_into().ok()?;
        bytes
            .iter()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            .then_some(Self(bytes))
    }

    pub fn as_str(&self) -> &str {
        // The bytes were checked to be ASCII hexadecimal.
        std::str::from_utf8(&self.0).unwrap_or_default()
    }
}

/// Where a request comes from.
#[derive(Clone, Copy, Debug)]
pub enum Origin {
    Local,
    Remote(Permissions),
}

impl Origin {
    /// The id of the device that sent the request, when a device did.
    pub fn peer(&self) -> Option<&str> {
        match self {
            Self::Local => None,
            Self::Remote(permissions) => permissions.peer.as_ref().map(PeerId::as_str),
        }
    }

    /// Decides the origin from the label of the calling window. Only `main` is local.
    pub(super) fn of_window(label: &str) -> Result<Self, &'static str> {
        match label {
            "main" => Ok(Self::Local),
            _ => Err("notPermitted"),
        }
    }

    /// Checks the access a request needs. Local is always permitted.
    pub(super) fn permits(self, access: Access) -> Result<(), &'static str> {
        let Self::Remote(permissions) = self else {
            return Ok(());
        };
        match access {
            // The server looked the peer up before it came here, so any remote origin is paired.
            Access::Paired => Ok(()),
            Access::Capability(capability) if permissions.granted.allows(capability) => Ok(()),
            Access::Files { write } => match permissions.files {
                Some(FilesMode::ReadWrite) => Ok(()),
                Some(FilesMode::Read) if !write => Ok(()),
                _ => Err("notPermitted"),
            },
            Access::LocalOnly => Err("localOnly"),
            Access::Capability(_) => Err("notPermitted"),
        }
    }

    /// Decides whether a lid change opens the administrator prompt.
    /// A remote origin never opens it: the one-time permission is given at the Mac.
    pub(super) fn lid_prompt(self, changes_system: bool, authorized: bool) -> Result<bool, &'static str> {
        match self {
            Self::Local => Ok(changes_system),
            Self::Remote(_) if !changes_system || authorized => Ok(false),
            Self::Remote(_) => Err("lidNeedsLocalPermission"),
        }
    }
}


/// Where the window that sent a request is: this device's own panel, or a window that controls a device.
#[derive(Debug, PartialEq)]
pub(super) enum Route {
    Local,
    /// The floating window of a recording: this device's own, with the rights of the person here, but only for the
    /// few requests that its controls need.
    Floating,
    /// The ⋯ menu of the floating panel (or of its preview), in its own window: it reads what it shows and hands each
    /// choice to its panel, nothing else.
    FloatingMenu,
    /// The card that asks about a call.
    MeetingCard,
    /// The global quick launcher: this device's own, limited to the launcher and execution actions it exposes.
    Launcher,
    /// The native Whiteboard Board window: local-only, full Board + library allowlist.
    WhiteboardBoard,
    /// Ephemeral Whiteboard Screen overlays & Controls strip: local-only, Screen host + capture only (NO library access).
    WhiteboardScreen,
    Preview,
    Device(String),
}

impl Route {
    /// Decides by the label of the window, and by nothing that the request holds. A device label
    /// is `remote-` and a device id, and the id must be one that this device controls.
    pub(super) fn of_window(label: &str, controls: impl Fn(&str) -> bool) -> Result<Self, &'static str> {
        if Origin::of_window(label).is_ok() {
            return Ok(Self::Local);
        }
        if label == meetings::floating::LABEL {
            return Ok(Self::Floating);
        }
        if label == crate::launcher::LABEL {
            return Ok(Self::Launcher);
        }
        if label == whiteboard::host::LABEL_BOARD {
            return Ok(Self::WhiteboardBoard);
        }
        if label == whiteboard::host::LABEL_CONTROLS || whiteboard::host::overlay_display_id(label).is_some() {
            return Ok(Self::WhiteboardScreen);
        }
        if label == meetings::floating::PREVIEW {
            return Ok(Self::Preview);
        }
        if label == meetings::floating::menu::LABEL || label == meetings::floating::menu::PREVIEW {
            return Ok(Self::FloatingMenu);
        }
        if label == meetings::floating::card::LABEL {
            return Ok(Self::MeetingCard);
        }
        match label.strip_prefix("remote-") {
            Some(id) if is_device_id(id) && controls(id) => Ok(Self::Device(id.to_owned())),
            _ => Err("notPermitted"),
        }
    }
}

/// 32 lowercase hexadecimal characters.
fn is_device_id(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// What happens to a request from a window.
#[derive(Debug, PartialEq)]
pub(super) enum Plan {
    /// It runs on this device, with the rights of the person here.
    Here,
    /// It goes to the device with this id, which checks it as for any paired device.
    Forward(String),
    Preview,
    Refuse,
}

/// What the floating window may ask: to start up, read the recording and its text, and run its own controls.
pub(super) fn floating_may(request: &Request) -> bool {
    matches!(
        request,
        Request::WindowReady
            | Request::GetMeetingsState
            | Request::GetMeetingLive
            | Request::RetryMeetingTranscription { .. }
            | Request::PauseMeetingRecording { .. }
            | Request::ResumeMeetingRecording { .. }
            | Request::StopMeetingRecording
            | Request::UpdateMeetingSummary { .. }
            | Request::SetMeetingLiveFormat { .. }
            | Request::SetMeetingSpeechModel { .. }
            | Request::RegenerateMeetingSummary { .. }
            | Request::ListMeetingModels { .. }
            | Request::GetMeetingBalance { .. }
            | Request::SetMeetingWindow { .. }
            | Request::OpenFloatingMenu { .. }
            | Request::UpdateFloatingMenu { .. }
            | Request::CloseFloatingMenu { .. }
            | Request::EditFloatingNotes { .. }
            | Request::SetFloatingOpacity { .. }
            | Request::SaveFloatingNotes { .. }
            | Request::HideMeetingWindow
            | Request::NameMeetingSpeaker { .. }
            | Request::RejectMeetingName { .. }
            | Request::OpenMeetingInApp { .. }
            | Request::OpenMeetingAudioSettings
            | Request::OpenMeetingPrivacySettings { .. }
    ) || matches!(request, Request::UpdateMeeting { change, .. } if change.is_live())
}

/// What the menu window of the floating panel may ask: what it shows, its own place, a choice for its panel, and to close.
pub(super) fn floating_menu_may(request: &Request) -> bool {
    matches!(request, Request::GetFloatingMenu | Request::FitFloatingMenu { .. } | Request::FloatingMenuAction { .. } | Request::CloseFloatingMenu { .. })
}

/// What the card of a call question may ask: what it says, its own place, and the answer.
pub(super) fn meeting_card_may(request: &Request) -> bool {
    matches!(request, Request::GetMeetingCard | Request::FitMeetingCard { .. } | Request::AnswerMeetingPrompt { .. })
}

impl Request {
    /// A request of the ⋯ menu of the floating panel: only the panel and its menu window send one.
    pub(super) fn is_floating_menu(&self) -> bool {
        matches!(
            self,
            Request::OpenFloatingMenu { .. }
                | Request::UpdateFloatingMenu { .. }
                | Request::CloseFloatingMenu { .. }
                | Request::GetFloatingMenu
                | Request::FitFloatingMenu { .. }
                | Request::FloatingMenuAction { .. }
        )
    }
}

/// The meeting that a write of the floating window touches: it must be the one the window shows (`floating::shows`).
pub(super) fn floating_meeting(request: &Request) -> Option<&str> {
    match request {
        Request::NameMeetingSpeaker { meeting, .. } | Request::RejectMeetingName { meeting, .. } => Some(meeting),
        Request::UpdateMeeting { id, .. }
        | Request::SaveFloatingNotes { id, .. }
        | Request::UpdateMeetingSummary { id }
        | Request::RegenerateMeetingSummary { id, .. } => Some(id),
        _ => None,
    }
}

/// What the global launcher window may ask: read its snapshot, manage its own window, and run direct actions.
pub(super) fn launcher_may(request: &Request) -> bool {
    matches!(
        request,
        Request::WindowReady
            | Request::GetViewer
            | Request::GetLauncherSnapshot
            | Request::RefreshLauncher
            | Request::HideLauncher { .. }
            | Request::ResizeLauncher { .. }
            | Request::OpenInApp { .. }
            // Off only: the way to the panel while it hides from a capture. The launcher never turns it on.
            | Request::SetHideWhileSharing { enabled: false }
            | Request::SetToolActive { .. }
            | Request::StartCaffeinateFor { .. }
            | Request::StartSelectedTools
            | Request::StopSelectedTools
            | Request::LaunchProxyApp { .. }
            | Request::LaunchWithProvider { .. }
            | Request::CopyProxyCommand { .. }
            | Request::SetProviderActive { .. }
            | Request::UseApplication { .. }
            | Request::EndAppMirror { .. }
            | Request::OpenScreen { .. }
            | Request::OpenShell { .. }
            | Request::OpenRemoteWindow { .. }
            | Request::CheckDevice { .. }
            | Request::GetCachedIcon { .. }
            | Request::RunAction { .. }
            | Request::RemoteCall { .. }
            | Request::StopMeetingRecording
            | Request::PauseMeetingRecording { .. }
            | Request::ResumeMeetingRecording { .. }
            | Request::AnswerMeetingPrompt { .. }
            | Request::ShowMeetingWindow
            | Request::OpenMeetingInApp { .. }
            | Request::SearchMeetings { .. }
            | Request::StartWhiteboardScreen
            | Request::OpenWhiteboardBoard { .. }
            | Request::CreateWhiteboardBoard { .. }
            | Request::FinishWhiteboardAll
            | Request::GetWhiteboardState
    )
}

/// What the native Whiteboard Board window may ask: startup, language/theme, host controls, and Boards library.
pub(super) fn whiteboard_board_may(request: &Request) -> bool {
    matches!(
        request,
        Request::WindowReady
            | Request::GetViewer
            | Request::GetPreferences
            | Request::GetSystemLanguage
            | Request::GetWhiteboardState
            | Request::StartWhiteboardScreen
            | Request::OpenWhiteboardBoard { .. }
            | Request::SwitchWhiteboardSurface { .. }
            | Request::ToggleWhiteboardBoardExpanded
            | Request::SetWhiteboardScreenMode { .. }
            | Request::ToggleWhiteboardContentHidden
            | Request::ToggleWhiteboardToolbarHidden
            | Request::SetWhiteboardStrokeActive { .. }
            | Request::FinishWhiteboardScreen
            | Request::FinishWhiteboardAll
            | Request::ListWhiteboardLibrary { .. }
            | Request::SearchWhiteboardTitles { .. }
            | Request::CreateWhiteboardFolder { .. }
            | Request::MoveWhiteboardFolder { .. }
            | Request::RenameWhiteboardFolder { .. }
            | Request::DeleteWhiteboardFolder { .. }
            | Request::CreateWhiteboardBoard { .. }
            | Request::OpenWhiteboardBoardRecord { .. }
            | Request::SaveWhiteboardBoard { .. }
            | Request::UpdateWhiteboardBoardMeta { .. }
            | Request::DeleteWhiteboardBoard { .. }
            | Request::StoreWhiteboardAsset { .. }
            | Request::ImportWhiteboardFile { .. }
            | Request::RecognizeWhiteboardInk { .. }
            | Request::ShareWhiteboardImage { .. }
            | Request::FetchWhiteboardImage { .. }
            | Request::CopyWhiteboardImage { .. }
            | Request::SaveWhiteboardPng { .. }
            | Request::SaveWhiteboardExportFile { .. }
            | Request::ReplyWhiteboardQuit { .. }
            | Request::ReadWhiteboardGallery
            | Request::WriteWhiteboardGallery { .. }
            | Request::SaveWhiteboardPreview { .. }
            | Request::SetWhiteboardCtrlHints { .. }
    )
}

/// What ephemeral Screen overlay and Controls windows may ask: host controls & capture ONLY (zero encrypted library access).
pub(super) fn whiteboard_screen_may(request: &Request) -> bool {
    matches!(
        request,
        Request::WindowReady
            | Request::GetViewer
            | Request::GetPreferences
            | Request::GetSystemLanguage
            | Request::GetWhiteboardState
            | Request::StartWhiteboardScreen
            | Request::OpenWhiteboardBoard { .. }
            | Request::SwitchWhiteboardSurface { .. }
            | Request::SetWhiteboardScreenMode { .. }
            | Request::ToggleWhiteboardContentHidden
            | Request::ToggleWhiteboardToolbarHidden
            | Request::BeginWhiteboardRegion
            | Request::ConfirmWhiteboardRegion { .. }
            | Request::CancelWhiteboardRegion
            | Request::SetWhiteboardScopeFull
            | Request::SetWhiteboardStrokeActive { .. }
            | Request::SetWhiteboardDisplayMarks { .. }
            | Request::ReassignWhiteboardDisplay { .. }
            | Request::FinishWhiteboardScreen
            | Request::FinishWhiteboardAll
            | Request::StoreWhiteboardScreenAsset { .. }
            | Request::RecognizeWhiteboardInk { .. }
            | Request::ShareWhiteboardImage { .. }
            | Request::FetchWhiteboardImage { .. }
            | Request::CopyWhiteboardImage { .. }
            | Request::CaptureWhiteboardScreen { .. }
            | Request::SaveWhiteboardPng { .. }
            | Request::RequestWhiteboardScreenCapture { .. }
            | Request::RequestWhiteboardScreenAction { .. }
            // The camera explains Screen Recording and then asks for it, as Settings does.
            | Request::RequestAppMirrorAccess { permission: crate::platform::MirrorPermission::ScreenRecording }
            | Request::OpenMeetingPrivacySettings { permission: super::MeetingPermission::ScreenRecording }
            | Request::SetWhiteboardOverlayUi { .. }
            | Request::ResizeWhiteboardControls { .. }
            | Request::SetWhiteboardCtrlHints { .. }
    )
}

pub(super) fn plan(route: &Route, request: &Request) -> Plan {
    match route {
        Route::Local | Route::Device(_) if request.is_floating_menu() || matches!(request,
            Request::EditFloatingNotes { .. } | Request::SetFloatingOpacity { .. } | Request::SaveFloatingNotes { .. }
                | Request::GetMeetingCard | Request::FitMeetingCard { .. }
        ) => Plan::Refuse,
        Route::Local if matches!(request, Request::ReplyWhiteboardQuit { .. } | Request::FetchWhiteboardImage { .. } | Request::ReadWhiteboardGallery | Request::WriteWhiteboardGallery { .. }) => Plan::Refuse,
        Route::Local => Plan::Here,
        Route::Floating if floating_may(request) => Plan::Here,
        Route::Floating => Plan::Refuse,
        Route::FloatingMenu if floating_menu_may(request) => Plan::Here,
        Route::FloatingMenu => Plan::Refuse,
        Route::MeetingCard if meeting_card_may(request) => Plan::Here,
        Route::MeetingCard => Plan::Refuse,
        Route::Launcher if launcher_may(request) => Plan::Here,
        Route::Launcher => Plan::Refuse,
        Route::WhiteboardBoard if whiteboard_board_may(request) => Plan::Here,
        Route::WhiteboardBoard => Plan::Refuse,
        Route::WhiteboardScreen if whiteboard_screen_may(request) => Plan::Here,
        Route::WhiteboardScreen => Plan::Refuse,
        Route::Preview => match request {
            Request::WindowReady => Plan::Here,
            Request::SetMeetingWindow { .. } | Request::HideMeetingWindow
            | Request::EditFloatingNotes { .. } | Request::SetFloatingOpacity { .. }
            | Request::OpenFloatingMenu { .. } | Request::UpdateFloatingMenu { .. } | Request::CloseFloatingMenu { .. } => Plan::Preview,
            _ => Plan::Refuse,
        },
        Route::Device(_) if request.is_controller_side() || matches!(request, Request::MaximizeAfterSetup | Request::PreviewMeetingWindow | Request::AssignMeetingSpeaker { .. }) => Plan::Refuse,
        Route::Device(_) if request.runs_on_viewer() => Plan::Here,
        Route::Device(id) => Plan::Forward(id.clone()),
    }
}

