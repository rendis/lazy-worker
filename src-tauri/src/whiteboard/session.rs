//! Platform-free workspace, multi-display screen annotation, and floating/expanded board state machine.
//!
//! Domain invariants enforced here (independent of OS adapters):
//! - Each monitor owns independent ephemeral in-memory Screen state (visibility, scope, mode, marks flag).
//! - Screen marks never move across monitors automatically when focus changes or a display disconnects.
//! - A pointer drag (stroke) locks input to the surface and display where it began until release.
//! - Only one surface (Screen on the active monitor OR Board) receives drawing input at a time.
//! - Returning to Screen parks the floating/expanded Board while preserving its bounds; switching back restores it.
//! - Floating Board starts centered at 60% of the usable display frame, clamped to available bounds.
//! - Expand fills the selected display's usable frame; Restore returns to the previous floating bounds.
//! - Hiding content (eye / `I`) affects only the active surface/monitor and passes input through on Screen;
//!   showing restores the previous Screen mode unless the user explicitly changed it.
//! - System lock, sleep, or display changes suspend private visibility and never auto-restore a private surface.

use super::display::{display_at_point, AspectFitTransform, DisplayId, DisplayInfo, Point, Rect};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Default floating Board size as a fraction of the usable display frame (`README.md`: 60%).
pub const FLOATING_FRACTION: f64 = 0.60;
/// Minimum floating Board dimensions in logical points.
pub const BOARD_MIN_WIDTH: f64 = 440.0;
pub const BOARD_MIN_HEIGHT: f64 = 320.0;
/// Minimum valid regional drawing scope in logical points.
pub const REGION_MIN_SIZE: f64 = 48.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Surface {
    Screen,
    Board,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ScreenMode {
    Draw,
    Interact,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ScreenScope {
    Full,
    /// Drawing and input are clipped to this display-local logical rectangle.
    Region { rect: Rect },
    /// Interactive full-display setup overlay while choosing/resizing a region; Cancel restores `previous`.
    SelectingRegion { previous: Box<ScreenScope> },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum BoardPresentation {
    Parked,
    Floating { frame: Rect },
    Expanded { display_id: DisplayId, restore: Rect },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WorkspaceState {
    Idle,
    Active,
    Suspended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SuspendReason {
    User,
    SystemLock,
    SystemSleep,
    DisplayChange,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "surface", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum StrokeOwner {
    Screen { display_id: DisplayId },
    Board,
}

/// Ephemeral in-memory state owned by a single monitor.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplaySession {
    pub display_id: DisplayId,
    pub name: String,
    pub connected: bool,
    pub last_width: f64,
    pub last_height: f64,
    pub mode: ScreenMode,
    pub scope: ScreenScope,
    pub content_hidden: bool,
    pub previous_mode_before_hide: Option<ScreenMode>,
    pub has_marks: bool,
}

impl DisplaySession {
    fn new(display: &DisplayInfo) -> Self {
        Self {
            display_id: display.id.clone(),
            name: display.name.clone(),
            connected: true,
            last_width: display.frame.width,
            last_height: display.frame.height,
            // Drawing starts only when something asks for it, never because a display joined the session.
            mode: ScreenMode::Interact,
            scope: ScreenScope::Full,
            content_hidden: false,
            previous_mode_before_hide: None,
            has_marks: false,
        }
    }
}

/// Declarative native overlay configuration computed by the domain for one connected display.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(tag = "mode", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum OverlayPlan {
    /// Window is hidden (`orderOut`, no input capture).
    Hidden,
    /// Marks remain visible, full display passes all mouse/scroll/drag through (`ignoresMouseEvents = true`).
    PassThrough { frame: Rect },
    /// Active drawing surface capturing pointer events strictly within `frame`.
    /// When scoped to a region, `frame` is the region's global rect and `local_offset` shifts the SVG origin
    /// so outside clicks/scroll/drags go natively to the underlying application without toggling modes.
    Interactive {
        frame: Rect,
        local_offset: Point,
        show_border: bool,
        selecting_region: bool,
        is_region: bool,
    },
}

/// Declarative native Board window state computed by the domain.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum BoardWindowPlan {
    Hidden,
    Visible {
        frame: Rect,
        expanded: bool,
        focused: bool,
        content_hidden: bool,
    },
}

/// Declarative native Controls strip state computed by the domain.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlsPlan {
    pub visible: bool,
    pub display_id: Option<DisplayId>,
    pub surface: Surface,
    pub screen_mode: ScreenMode,
    pub toolbar_hidden: bool,
}

/// Complete declarative plan that any OS host adapter executes after a state transition.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostPlan {
    pub workspace_state: WorkspaceState,
    pub active_surface: Surface,
    pub active_display: Option<DisplayId>,
    pub active_region: Option<Rect>,
    pub capturing: bool,
    pub overlays: BTreeMap<DisplayId, OverlayPlan>,
    pub board: BoardWindowPlan,
    pub controls: ControlsPlan,
    pub restore_previous_app: bool,
    /// When focus transfers between monitors in Screen mode, carries the newly active display id
    /// so the host can show a brief display identifier badge.
    pub focus_transferred_to: Option<DisplayId>,
}

impl HostPlan {
    /// Whether a window of the plan takes the keyboard from the app behind.
    pub fn takes_keyboard(&self) -> bool {
        self.overlays.values().any(|overlay| matches!(overlay, OverlayPlan::Interactive { .. }))
            || matches!(self.board, BoardWindowPlan::Visible { focused: true, .. })
    }

    /// Leaves no window on screen. The session stays as it is, so the next plan shows it again.
    pub fn hide_windows(&mut self) {
        self.capturing = false;
        self.controls.visible = false;
        self.board = BoardWindowPlan::Hidden;
        for overlay in self.overlays.values_mut() {
            *overlay = OverlayPlan::Hidden;
        }
    }
}

/// Result of explicitly reassigning a disconnected display's marks to an active display.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reassignment {
    pub from_display: DisplayId,
    pub to_display: DisplayId,
    pub transform: AspectFitTransform,
}

/// Platform-free Whiteboard workspace state.
#[derive(Clone, Debug)]
pub struct Workspace {
    state: WorkspaceState,
    active_surface: Surface,
    active_display: Option<DisplayId>,
    capturing: bool,
    toolbar_hidden: bool,
    board_open: bool,
    board_presentation: BoardPresentation,
    last_board_presentation: Option<BoardPresentation>,
    board_content_hidden: bool,
    displays: BTreeMap<DisplayId, DisplayInfo>,
    screen_sessions: BTreeMap<DisplayId, DisplaySession>,
    stroke_lock: Option<StrokeOwner>,
    pending_pointer: Option<Point>,
    suspend_reason: Option<SuspendReason>,
}

impl Default for Workspace {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl Workspace {
    pub fn new(displays: Vec<DisplayInfo>) -> Self {
        let mut map = BTreeMap::new();
        for display in displays {
            map.insert(display.id.clone(), display);
        }
        Self {
            state: WorkspaceState::Idle,
            active_surface: Surface::Screen,
            active_display: None,
            capturing: false,
            toolbar_hidden: false,
            board_open: false,
            board_presentation: BoardPresentation::Parked,
            last_board_presentation: None,
            board_content_hidden: false,
            displays: map,
            screen_sessions: BTreeMap::new(),
            stroke_lock: None,
            pending_pointer: None,
            suspend_reason: None,
        }
    }

    pub fn state(&self) -> WorkspaceState {
        self.state
    }

    pub fn active_surface(&self) -> Surface {
        self.active_surface
    }

    pub fn active_display(&self) -> Option<&DisplayId> {
        self.active_display.as_ref()
    }

    pub fn displays(&self) -> Vec<DisplayInfo> {
        self.displays.values().cloned().collect()
    }

    #[cfg(test)]
    pub fn display_session(&self, id: &DisplayId) -> Option<&DisplaySession> {
        self.screen_sessions.get(id)
    }

    pub fn disconnected_sessions_with_marks(&self) -> Vec<&DisplaySession> {
        self.screen_sessions
            .values()
            .filter(|session| !session.connected && session.has_marks)
            .collect()
    }

    pub fn any_screen_marks(&self) -> bool {
        self.screen_sessions.values().any(|session| session.has_marks)
    }

    pub fn active_display_has_marks(&self) -> bool {
        self.active_display.as_ref().and_then(|id| self.screen_sessions.get(id)).is_some_and(|session| session.has_marks)
    }

    pub fn board_presentation(&self) -> &BoardPresentation {
        &self.board_presentation
    }

    /// Whether the active display takes the pointer for drawing.
    fn is_drawing(&self) -> bool {
        self.state == WorkspaceState::Active
            && self.active_surface == Surface::Screen
            && self.active_display.as_ref()
                .and_then(|id| self.screen_sessions.get(id))
                .is_some_and(|session| session.mode == ScreenMode::Draw && !session.content_hidden)
    }

    fn connected_list(&self) -> Vec<DisplayInfo> {
        self.displays.values().cloned().collect()
    }

    fn primary_display(&self) -> Option<&DisplayInfo> {
        self.displays
            .values()
            .find(|display| display.primary)
            .or_else(|| self.displays.values().next())
    }

    fn resolve_display_for_pointer(&self, pointer: Option<Point>) -> Option<DisplayId> {
        if let Some(point) = pointer {
            let list = self.connected_list();
            if let Some(found) = display_at_point(&list, point) {
                return Some(found.id.clone());
            }
        }
        self.active_display
            .as_ref()
            .filter(|id| self.displays.contains_key(*id))
            .cloned()
            .or_else(|| self.primary_display().map(|d| d.id.clone()))
    }

    fn ensure_screen_session(&mut self, display_id: &DisplayId) {
        if let Some(display) = self.displays.get(display_id) {
            self.screen_sessions
                .entry(display_id.clone())
                .and_modify(|session| {
                    session.connected = true;
                    session.last_width = display.frame.width;
                    session.last_height = display.frame.height;
                })
                .or_insert_with(|| DisplaySession::new(display));
        }
    }

    /// Starts or raises Screen annotation on the display under `pointer` without resetting existing marks.
    pub fn start_screen(&mut self, pointer: Option<Point>) -> HostPlan {
        self.capturing = false;
        let target = self.resolve_display_for_pointer(pointer);
        let prev_active = self.active_display.clone();
        if let Some(display_id) = target {
            self.ensure_screen_session(&display_id);
            self.active_display = Some(display_id.clone());
            if let Some(session) = self.screen_sessions.get_mut(&display_id) {
                if !session.content_hidden {
                    session.mode = ScreenMode::Draw;
                }
            }
        }
        // Returning to Screen parks an open Board while preserving its floating/expanded bounds.
        if self.board_open && !matches!(self.board_presentation, BoardPresentation::Parked) {
            self.last_board_presentation = Some(self.board_presentation.clone());
            self.board_presentation = BoardPresentation::Parked;
        }
        self.active_surface = Surface::Screen;
        self.state = WorkspaceState::Active;
        self.suspend_reason = None;
        let transferred = self
            .active_display
            .clone()
            .filter(|id| prev_active.as_ref() != Some(id));
        self.plan(false, transferred)
    }

    /// Opens or raises the infinite Board on `preferred_display` (or active/primary display).
    /// When `floating` is true, starts centered at 60% of the usable display frame unless restoring prior bounds.
    pub fn open_board(&mut self, preferred_display: Option<DisplayId>, floating: bool) -> HostPlan {
        self.capturing = false;
        let display = preferred_display
            .and_then(|id| self.displays.get(&id).cloned())
            .or_else(|| self.active_display.as_ref().and_then(|id| self.displays.get(id).cloned()))
            .or_else(|| self.primary_display().cloned());

        if let Some(display) = display {
            self.board_open = true;
            if matches!(self.board_presentation, BoardPresentation::Parked) {
                if let Some(saved) = self.last_board_presentation.take() {
                    self.board_presentation = self.reconcile_board_presentation(saved, &display);
                } else {
                    let default_float = Rect::centered_fraction(
                        display.visible_frame,
                        FLOATING_FRACTION,
                        BOARD_MIN_WIDTH,
                        BOARD_MIN_HEIGHT,
                    );
                    self.board_presentation = if floating {
                        BoardPresentation::Floating { frame: default_float }
                    } else {
                        BoardPresentation::Expanded {
                            display_id: display.id.clone(),
                            restore: default_float,
                        }
                    };
                }
            }
        }
        self.sync_board_display();
        self.active_surface = Surface::Board;
        self.state = WorkspaceState::Active;
        self.suspend_reason = None;
        self.plan(false, None)
    }

    /// Switches between Screen and Board without discarding either surface's contents.
    pub fn switch_surface(&mut self, surface: Surface, pointer: Option<Point>) -> HostPlan {
        self.capturing = false;
        if self.stroke_lock.is_some() {
            return self.plan(false, None);
        }
        match surface {
            Surface::Screen => self.start_screen(pointer),
            Surface::Board => self.open_board(self.active_display.clone(), true),
        }
    }

    // A parked board keeps its own display even if the pointer crossed monitors on Screen.
    fn sync_board_display(&mut self) {
        self.active_display = match &self.board_presentation {
            BoardPresentation::Parked => return,
            BoardPresentation::Expanded { display_id, .. } => Some(display_id.clone()),
            BoardPresentation::Floating { frame } => self.display_containing_rect(*frame).map(|d| d.id.clone()),
        };
    }

    /// Toggles Board between Floating and Expanded (`Shift+Return`), preserving prior floating bounds.
    pub fn toggle_board_expanded(&mut self) -> HostPlan {
        if !self.board_open || self.active_surface != Surface::Board {
            return self.plan(false, None);
        }
        let next = match self.board_presentation.clone() {
            BoardPresentation::Floating { frame } => {
                let target_display = self
                    .display_containing_rect(frame)
                    .or_else(|| self.active_display.as_ref().and_then(|id| self.displays.get(id)))
                    .or_else(|| self.primary_display())
                    .cloned();
                match target_display {
                    Some(display) => {
                        self.active_display = Some(display.id.clone());
                        BoardPresentation::Expanded {
                            display_id: display.id,
                            restore: frame,
                        }
                    }
                    None => BoardPresentation::Floating { frame },
                }
            }
            BoardPresentation::Expanded { restore, display_id } => {
                let frame = if let Some(display) = self.displays.get(&display_id).or_else(|| self.primary_display()) {
                    restore.clamp_within(display.visible_frame, BOARD_MIN_WIDTH, BOARD_MIN_HEIGHT)
                } else {
                    restore
                };
                BoardPresentation::Floating { frame }
            }
            BoardPresentation::Parked => BoardPresentation::Parked,
        };
        self.board_presentation = next;
        self.plan(false, None)
    }

    /// Records a user drag or resize of the floating Board, including dragging across displays.
    pub fn set_floating_board_frame(&mut self, frame: Rect) -> HostPlan {
        if !self.board_open || !frame.is_valid() {
            return self.plan(false, None);
        }
        let target_display = self
            .display_containing_rect(frame)
            .or_else(|| self.primary_display())
            .cloned();
        if let Some(display) = target_display {
            let clamped = frame.clamp_within(display.visible_frame, BOARD_MIN_WIDTH, BOARD_MIN_HEIGHT);
            self.active_display = Some(display.id);
            self.board_presentation = BoardPresentation::Floating { frame: clamped };
        }
        self.plan(false, None)
    }

    /// Sets Draw vs Interact (Cursor pass-through) on the active display.
    pub fn set_screen_mode(&mut self, mode: ScreenMode) -> HostPlan {
        if self.stroke_lock.is_some() {
            return self.plan(false, None);
        }
        let was_drawing = self.is_drawing();
        if let Some(id) = self.active_display.clone() {
            self.ensure_screen_session(&id);
            if let Some(session) = self.screen_sessions.get_mut(&id) {
                session.mode = mode;
                match mode {
                    // Nobody draws on marks they cannot see.
                    ScreenMode::Draw => {
                        session.content_hidden = false;
                        session.previous_mode_before_hide = None;
                    }
                    ScreenMode::Interact if session.content_hidden => session.previous_mode_before_hide = Some(mode),
                    ScreenMode::Interact => {}
                }
                if mode == ScreenMode::Interact {
                    if let ScreenScope::SelectingRegion { previous } = &session.scope {
                        session.scope = (**previous).clone();
                    }
                }
            }
        }
        // Passing pointer events through does not release keyboard focus on its own.
        self.plan(was_drawing && !self.is_drawing(), None)
    }

    /// Toggles Hide content (eye / `I`) on the active surface only.
    /// On Screen, hides annotations on the active monitor and temporarily passes input through;
    /// showing restores the prior mode unless the user explicitly changed it.
    pub fn toggle_content_hidden(&mut self) -> HostPlan {
        if self.state != WorkspaceState::Active {
            return self.plan(false, None);
        }
        let was_drawing = self.is_drawing();
        match self.active_surface {
            Surface::Board => {
                self.board_content_hidden = !self.board_content_hidden;
            }
            Surface::Screen => {
                if let Some(id) = self.active_display.clone() {
                    if !self.screen_sessions.contains_key(&id) {
                        // The display of the session was unplugged: nothing to hide here, so begin on this one.
                        return self.set_screen_mode(ScreenMode::Draw);
                    }
                    if let Some(session) = self.screen_sessions.get_mut(&id) {
                        if !session.content_hidden {
                            session.previous_mode_before_hide = Some(session.mode);
                            session.content_hidden = true;
                            session.mode = ScreenMode::Interact;
                        } else {
                            session.content_hidden = false;
                            if let Some(prev) = session.previous_mode_before_hide.take() {
                                session.mode = prev;
                            }
                        }
                    }
                }
            }
        }
        self.plan(was_drawing && !self.is_drawing(), None)
    }

    /// Toggles toolbar visibility alone (`Shift+B`), preserving surface contents and hidden state.
    pub fn toggle_toolbar_hidden(&mut self) -> HostPlan {
        self.toolbar_hidden = !self.toolbar_hidden;
        self.plan(false, None)
    }

    /// Marks whether the given display currently has any ephemeral Screen objects.
    pub fn set_display_has_marks(&mut self, display_id: &DisplayId, has_marks: bool) {
        if let Some(session) = self.screen_sessions.get_mut(display_id) {
            session.has_marks = has_marks;
        }
    }

    /// Enters interactive region selection on the active display (`SelectingRegion`).
    pub fn begin_region_selection(&mut self) -> HostPlan {
        if self.active_surface != Surface::Screen || self.stroke_lock.is_some() {
            return self.plan(false, None);
        }
        if let Some(id) = self.active_display.clone() {
            self.ensure_screen_session(&id);
            if let Some(session) = self.screen_sessions.get_mut(&id) {
                if !matches!(session.scope, ScreenScope::SelectingRegion { .. }) {
                    let previous = session.scope.clone();
                    session.scope = ScreenScope::SelectingRegion {
                        previous: Box::new(previous),
                    };
                    session.content_hidden = false;
                    session.mode = ScreenMode::Draw;
                }
            }
        }
        self.plan(false, None)
    }

    /// Confirms a display-local drawing region rectangle on the active display.
    pub fn confirm_region(&mut self, local_rect: Rect) -> HostPlan {
        if let Some(id) = self.active_display.clone() {
            if let Some(display) = self.displays.get(&id).cloned() {
                if let Some(clamped) =
                    local_rect.clamp_local(display.frame.width, display.frame.height, REGION_MIN_SIZE)
                {
                    self.ensure_screen_session(&id);
                    if let Some(session) = self.screen_sessions.get_mut(&id) {
                        session.scope = ScreenScope::Region { rect: clamped };
                        session.mode = ScreenMode::Draw;
                        session.content_hidden = false;
                    }
                }
            }
        }
        self.plan(false, None)
    }

    /// Cancels active region selection, restoring the previous scope.
    pub fn cancel_region_selection(&mut self) -> HostPlan {
        if let Some(id) = self.active_display.clone() {
            if let Some(session) = self.screen_sessions.get_mut(&id) {
                if let ScreenScope::SelectingRegion { previous } = &session.scope {
                    session.scope = (**previous).clone();
                }
            }
        }
        self.plan(false, None)
    }

    /// Expands the active display's drawing scope back to the full display (revealing marks outside the prior region).
    pub fn set_scope_full(&mut self) -> HostPlan {
        if let Some(id) = self.active_display.clone() {
            if let Some(session) = self.screen_sessions.get_mut(&id) {
                session.scope = ScreenScope::Full;
            }
        }
        self.plan(false, None)
    }

    /// Temporarily own the entire display for a crop or modal preview, leaving scope and visibility intact.
    pub fn set_capturing(&mut self, display: &DisplayId, active: bool) -> Option<HostPlan> {
        if self.state != WorkspaceState::Active || self.active_surface != Surface::Screen
            || self.active_display.as_ref() != Some(display) || self.capturing == active
        {
            return None;
        }
        self.capturing = active;
        // The camera takes the keyboard for its crop and preview, so cursor mode gives it back.
        Some(self.plan(!active && !self.is_drawing(), None))
    }

    /// The page of an overlay is gone, and its marks with it. The display stops taking input while the page reloads.
    pub fn on_overlay_lost(&mut self, display: &DisplayId) -> HostPlan {
        let was_drawing = self.is_drawing();
        if self.active_display.as_ref() == Some(display) {
            self.capturing = false;
            self.stroke_lock = None;
        }
        if let Some(session) = self.screen_sessions.get_mut(display) {
            session.has_marks = false;
            session.mode = ScreenMode::Interact;
            session.content_hidden = false;
            session.previous_mode_before_hide = None;
            if let ScreenScope::SelectingRegion { previous } = &session.scope {
                session.scope = (**previous).clone();
            }
        }
        self.plan(was_drawing && !self.is_drawing(), None)
    }

    /// Locks active drag ownership to `owner` so pointer crossing cannot switch displays mid-stroke.
    pub fn begin_stroke(&mut self, owner: StrokeOwner) {
        self.stroke_lock = Some(owner);
    }

    /// Releases the active drag lock and re-evaluates any deferred pointer crossing.
    pub fn end_stroke(&mut self) -> HostPlan {
        self.stroke_lock = None;
        if let Some(point) = self.pending_pointer.take() {
            return self.on_pointer_moved(point);
        }
        self.plan(false, None)
    }

    /// Handles pointer motion across displays. Never switches displays mid-stroke and never moves ink.
    pub fn on_pointer_moved(&mut self, global: Point) -> HostPlan {
        if self.capturing || self.state != WorkspaceState::Active || self.active_surface != Surface::Screen {
            return self.plan(false, None);
        }
        if self.stroke_lock.is_some() {
            self.pending_pointer = Some(global);
            return self.plan(false, None);
        }
        let list = self.connected_list();
        let Some(target) = display_at_point(&list, global) else {
            return self.plan(false, None);
        };
        let target_id = target.id.clone();
        if self.active_display.as_ref() == Some(&target_id) {
            return self.plan(false, None);
        }
        // Cancel any in-progress region setup on the previous display before transferring focus.
        if let Some(prev_id) = self.active_display.clone() {
            if let Some(prev) = self.screen_sessions.get_mut(&prev_id) {
                if let ScreenScope::SelectingRegion { previous } = &prev.scope {
                    prev.scope = (**previous).clone();
                }
            }
        }
        let was_drawing = self.is_drawing();
        let first_visit = !self.screen_sessions.contains_key(&target_id);
        self.ensure_screen_session(&target_id);
        if let Some(session) = self.screen_sessions.get_mut(&target_id) {
            // Moving the pointer keeps cursor mode: only an explicit action takes the clicks of another display.
            if !was_drawing {
                session.mode = ScreenMode::Interact;
            } else if first_visit {
                session.mode = ScreenMode::Draw;
            }
        }
        self.active_display = Some(target_id.clone());
        self.plan(was_drawing && !self.is_drawing(), Some(target_id))
    }

    fn shortcut_resumes_drawing(&self) -> bool {
        self.active_surface == Surface::Screen && !self.is_drawing()
    }

    /// Global shortcut (`Option+Shift+D`, `README.md`):
    /// - From `Idle`: start Screen on the display under `pointer`.
    /// - From `Suspended`: resume restoring previous visibility choices.
    /// - From `Active` in Screen `Interact` (or hidden): reactivate Draw on the active/pointed display.
    /// - From Screen Draw: pass input through to apps. From Board: suspend and restore the prior app.
    pub fn on_global_shortcut(&mut self, pointer: Option<Point>) -> HostPlan {
        if self.capturing {
            return self.suspend(SuspendReason::User);
        }
        match self.state {
            WorkspaceState::Idle => self.start_screen(pointer),
            WorkspaceState::Suspended => {
                self.state = WorkspaceState::Active;
                self.suspend_reason = None;
                self.plan(false, None)
            }
            WorkspaceState::Active => {
                if self.active_surface == Surface::Screen {
                    if self.shortcut_resumes_drawing() {
                        if let Some(target) = self.resolve_display_for_pointer(pointer) {
                            self.ensure_screen_session(&target);
                            self.active_display = Some(target.clone());
                            if let Some(session) = self.screen_sessions.get_mut(&target) {
                                session.content_hidden = false;
                                session.mode = ScreenMode::Draw;
                                session.previous_mode_before_hide = None;
                            }
                        }
                        return self.plan(false, None);
                    }
                    return self.set_screen_mode(ScreenMode::Interact);
                }
                self.suspend(SuspendReason::User)
            }
        }
    }

    /// Suspends all Whiteboard windows without clearing any Screen marks or Board state.
    pub fn suspend(&mut self, reason: SuspendReason) -> HostPlan {
        self.capturing = false;
        self.stroke_lock = None;
        self.pending_pointer = None;
        if self.state == WorkspaceState::Active {
            self.state = WorkspaceState::Suspended;
            self.suspend_reason = Some(reason);
        } else if self.state == WorkspaceState::Suspended && reason != SuspendReason::User {
            // Escalate privacy reason so lock/sleep/display change blocks automatic restoration.
            self.suspend_reason = Some(reason);
        }
        self.plan(reason == SuspendReason::User, None)
    }

    /// Reconciles display topology changes (unplug, replug, scale/resolution/origin changes).
    /// Retains disconnected sessions in memory without revealing marks on another display,
    /// and never auto-restores a private surface after a display change.
    pub fn on_displays_changed(&mut self, next: Vec<DisplayInfo>) -> HostPlan {
        let was_drawing = self.is_drawing();
        self.capturing = false;
        let mut next_map = BTreeMap::new();
        for display in next {
            next_map.insert(display.id.clone(), display);
        }

        // Mark disconnected sessions while keeping them intact in memory.
        for (id, session) in &mut self.screen_sessions {
            if let Some(display) = next_map.get(id) {
                session.connected = true;
                session.name.clone_from(&display.name);
                session.last_width = display.frame.width;
                session.last_height = display.frame.height;
                if let ScreenScope::Region { rect } = session.scope {
                    session.scope = match rect.clamp_local(display.frame.width, display.frame.height, REGION_MIN_SIZE) {
                        Some(clamped) => ScreenScope::Region { rect: clamped },
                        None => ScreenScope::Full,
                    };
                }
            } else {
                session.connected = false;
                if let ScreenScope::SelectingRegion { previous } = &session.scope {
                    session.scope = (**previous).clone();
                }
            }
        }

        self.displays = next_map;

        // If the active display disappeared, move active pointer target without copying/revealing disconnected ink.
        if self.active_display.as_ref().is_some_and(|id| !self.displays.contains_key(id)) {
            self.stroke_lock = None;
            self.pending_pointer = None;
            self.active_display = self.primary_display().map(|d| d.id.clone());
        }

        // Re-clamp Board presentation into valid visible bounds if its display changed or vanished.
        if let Some(primary) = self.primary_display().cloned() {
            self.board_presentation = self.reconcile_board_presentation(self.board_presentation.clone(), &primary);
            self.sync_board_display();
            if let Some(saved) = self.last_board_presentation.clone() {
                self.last_board_presentation = Some(self.reconcile_board_presentation(saved, &primary));
            }
        }

        // Never auto-restore a suspended private surface on display change; if Board was active and private, keep visibility safe.
        if self.state == WorkspaceState::Suspended {
            self.suspend_reason = Some(SuspendReason::DisplayChange);
        }

        self.plan(was_drawing && !self.is_drawing(), None)
    }

    /// Compute the transfer without discarding the source. Revalidate after delivery,
    /// since a display may reconnect, resize or switch while the editors exchange marks.
    pub fn prepare_reassignment(&self, from_display: &DisplayId, to_display: &DisplayId) -> Option<Reassignment> {
        let target = self.displays.get(to_display)?;
        let source = self.screen_sessions.get(from_display)?;
        if source.connected || !source.has_marks || self.state != WorkspaceState::Active
            || self.active_surface != Surface::Screen || self.active_display.as_ref() != Some(to_display)
            || self.capturing || self.stroke_lock.is_some()
        {
            return None;
        }
        let transform = AspectFitTransform::between(
            (source.last_width, source.last_height),
            (target.frame.width, target.frame.height),
        )?;
        Some(Reassignment {
            from_display: from_display.clone(),
            to_display: to_display.clone(),
            transform,
        })
    }

    pub fn confirm_reassignment(&mut self, transfer: &Reassignment) -> Option<HostPlan> {
        if self.prepare_reassignment(&transfer.from_display, &transfer.to_display).as_ref() != Some(transfer) {
            return None;
        }
        self.screen_sessions.remove(&transfer.from_display);
        self.ensure_screen_session(&transfer.to_display);
        self.set_display_has_marks(&transfer.to_display, true);
        Some(self.plan(false, None))
    }

    /// Closes the Board alone, for one that was deleted. Screen marks stay, passing input through. The person is in
    /// the window that deleted it, so no other app comes forward.
    pub fn close_board(&mut self) -> HostPlan {
        self.board_open = false;
        self.board_presentation = BoardPresentation::Parked;
        self.last_board_presentation = None;
        self.board_content_hidden = false;
        if self.active_surface == Surface::Board {
            self.stroke_lock = None;
            self.active_surface = Surface::Screen;
            for session in self.screen_sessions.values_mut() {
                session.mode = ScreenMode::Interact;
            }
            if self.screen_sessions.is_empty() {
                self.toolbar_hidden = false;
                self.state = WorkspaceState::Idle;
                self.suspend_reason = None;
            }
        }
        self.plan(false, None)
    }

    /// Ends the temporary Screen session, dropping every monitor's in-memory state.
    pub fn finish_screen(&mut self) -> HostPlan {
        self.capturing = false;
        self.toolbar_hidden = false;
        self.screen_sessions.clear();
        self.stroke_lock = None;
        self.pending_pointer = None;
        if self.board_open {
            self.switch_surface(Surface::Board, None)
        } else {
            self.state = WorkspaceState::Idle;
            self.suspend_reason = None;
            self.plan(true, None)
        }
    }

    /// Ends both Screen (dropping temporary layers) and closes/parks the active Board window.
    pub fn finish_all(&mut self) -> HostPlan {
        self.capturing = false;
        self.toolbar_hidden = false;
        self.screen_sessions.clear();
        self.stroke_lock = None;
        self.pending_pointer = None;
        self.board_open = false;
        self.board_presentation = BoardPresentation::Parked;
        self.last_board_presentation = None;
        self.board_content_hidden = false;
        self.state = WorkspaceState::Idle;
        self.suspend_reason = None;
        self.plan(true, None)
    }

    fn display_containing_rect(&self, rect: Rect) -> Option<&DisplayInfo> {
        let center = rect.center();
        let list = self.connected_list();
        display_at_point(&list, center)
            .and_then(|d| self.displays.get(&d.id))
            .or_else(|| self.primary_display())
    }

    fn reconcile_board_presentation(&self, presentation: BoardPresentation, fallback: &DisplayInfo) -> BoardPresentation {
        match presentation {
            BoardPresentation::Parked => BoardPresentation::Parked,
            BoardPresentation::Floating { frame } => {
                let host = self.display_containing_rect(frame).unwrap_or(fallback);
                BoardPresentation::Floating {
                    frame: frame.clamp_within(host.visible_frame, BOARD_MIN_WIDTH, BOARD_MIN_HEIGHT),
                }
            }
            BoardPresentation::Expanded { display_id, restore } => {
                let host = self.displays.get(&display_id).unwrap_or(fallback);
                BoardPresentation::Expanded {
                    display_id: host.id.clone(),
                    restore: restore.clamp_within(host.visible_frame, BOARD_MIN_WIDTH, BOARD_MIN_HEIGHT),
                }
            }
        }
    }

    /// Computes the exact overlay plan for one connected display.
    pub fn overlay_plan(&self, display_id: &DisplayId) -> OverlayPlan {
        if self.state != WorkspaceState::Active {
            return OverlayPlan::Hidden;
        }
        let Some(display) = self.displays.get(display_id) else {
            return OverlayPlan::Hidden;
        };
        let Some(session) = self.screen_sessions.get(display_id) else {
            return OverlayPlan::Hidden;
        };
        if !session.connected || session.content_hidden {
            return OverlayPlan::Hidden;
        }
        // Only the active display in Screen Draw mode captures input; every other display (or Board active)
        // stays visible and passes clicks/scroll/drags straight through.
        let is_active_screen =
            self.active_surface == Surface::Screen && self.active_display.as_ref() == Some(display_id);
        if !is_active_screen || session.mode == ScreenMode::Interact {
            let frame = match session.scope {
                ScreenScope::Region { rect } => display.local_rect_to_global(rect),
                _ => display.frame,
            };
            return OverlayPlan::PassThrough { frame };
        }
        match &session.scope {
            ScreenScope::Full => OverlayPlan::Interactive {
                frame: display.frame,
                local_offset: Point::new(0.0, 0.0),
                show_border: true,
                selecting_region: false,
                is_region: false,
            },
            ScreenScope::SelectingRegion { .. } => OverlayPlan::Interactive {
                frame: display.frame,
                local_offset: Point::new(0.0, 0.0),
                show_border: false,
                selecting_region: true,
                is_region: false,
            },
            ScreenScope::Region { rect } => OverlayPlan::Interactive {
                frame: display.local_rect_to_global(*rect),
                local_offset: Point::new(rect.x, rect.y),
                show_border: true,
                selecting_region: false,
                is_region: true,
            },
        }
    }

    pub fn plan(&self, restore_previous_app: bool, focus_transferred_to: Option<DisplayId>) -> HostPlan {
        let mut overlays = BTreeMap::new();
        for id in self.displays.keys() {
            overlays.insert(id.clone(), self.overlay_plan(id));
        }

        let board = if self.state != WorkspaceState::Active || !self.board_open {
            BoardWindowPlan::Hidden
        } else {
            match &self.board_presentation {
                BoardPresentation::Parked => BoardWindowPlan::Hidden,
                BoardPresentation::Floating { frame } => BoardWindowPlan::Visible {
                    frame: *frame,
                    expanded: false,
                    focused: self.active_surface == Surface::Board,
                    content_hidden: self.board_content_hidden,
                },
                BoardPresentation::Expanded { display_id, .. } => {
                    let frame = self
                        .displays
                        .get(display_id)
                        .or_else(|| self.primary_display())
                        .map_or(Rect::new(0.0, 0.0, 1280.0, 800.0), |d| d.visible_frame);
                    BoardWindowPlan::Visible {
                        frame,
                        expanded: true,
                        focused: self.active_surface == Surface::Board,
                        content_hidden: self.board_content_hidden,
                    }
                }
            }
        };

        let screen_mode = self
            .active_display
            .as_ref()
            .and_then(|id| self.screen_sessions.get(id))
            .map_or(ScreenMode::Interact, |session| session.mode);

        let controls = ControlsPlan {
            visible: self.state == WorkspaceState::Active
                && self.active_surface == Surface::Screen
                && !self.capturing
                && !self.toolbar_hidden,
            display_id: self.active_display.clone(),
            surface: self.active_surface,
            screen_mode,
            toolbar_hidden: self.toolbar_hidden,
        };

        HostPlan {
            workspace_state: self.state,
            active_surface: self.active_surface,
            active_display: self.active_display.clone(),
            capturing: self.capturing,
            active_region: self.active_display.as_ref().and_then(|id| self.screen_sessions.get(id)).and_then(|s| match s.scope {
                ScreenScope::Region { rect } => Some(rect),
                _ => None,
            }),
            overlays,
            board,
            controls,
            restore_previous_app,
            focus_transferred_to,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dual_displays() -> Vec<DisplayInfo> {
        vec![
            DisplayInfo {
                id: DisplayId::new("primary"),
                name: "Built-in Retina".into(),
                frame: Rect::new(0.0, 0.0, 1512.0, 982.0),
                visible_frame: Rect::new(0.0, 37.0, 1512.0, 900.0),
                scale: 2.0,
                primary: true,
            },
            DisplayInfo {
                id: DisplayId::new("external"),
                name: "Studio Left".into(),
                frame: Rect::new(-1920.0, -100.0, 1920.0, 1080.0),
                visible_frame: Rect::new(-1920.0, -75.0, 1920.0, 1055.0),
                scale: 1.0,
                primary: false,
            },
        ]
    }

    #[test]
    fn screen_starts_on_pointed_display_and_keeps_other_monitors_passthrough() {
        let mut ws = Workspace::new(dual_displays());
        let plan = ws.start_screen(Some(Point::new(-500.0, 200.0)));
        assert_eq!(plan.active_display, Some(DisplayId::new("external")));
        assert_eq!(
            plan.overlays.get(&DisplayId::new("external")),
            Some(&OverlayPlan::Interactive {
                frame: Rect::new(-1920.0, -100.0, 1920.0, 1080.0),
                local_offset: Point::new(0.0, 0.0),
                show_border: true,
                selecting_region: false,
                is_region: false,
            })
        );
        assert_eq!(plan.overlays.get(&DisplayId::new("primary")), Some(&OverlayPlan::Hidden));
    }

    #[test]
    fn pointer_crossing_never_switches_display_mid_stroke_and_re_evaluates_on_release() {
        let mut ws = Workspace::new(dual_displays());
        ws.start_screen(Some(Point::new(200.0, 200.0)));
        assert_eq!(ws.active_display(), Some(&DisplayId::new("primary")));

        ws.begin_stroke(StrokeOwner::Screen {
            display_id: DisplayId::new("primary"),
        });
        let mid = ws.on_pointer_moved(Point::new(-400.0, 200.0));
        assert_eq!(mid.active_display, Some(DisplayId::new("primary")));
        assert_eq!(mid.focus_transferred_to, None);

        let after = ws.end_stroke();
        assert_eq!(after.active_display, Some(DisplayId::new("external")));
        assert_eq!(after.focus_transferred_to, Some(DisplayId::new("external")));
        // Previous display keeps its marks visible in pass-through mode.
        assert_eq!(
            after.overlays.get(&DisplayId::new("primary")),
            Some(&OverlayPlan::PassThrough {
                frame: Rect::new(0.0, 0.0, 1512.0, 982.0),
            })
        );
    }

    #[test]
    fn region_scope_clips_native_overlay_window_to_global_rect_leaving_exterior_clickable() {
        let mut ws = Workspace::new(dual_displays());
        ws.start_screen(Some(Point::new(-500.0, 200.0)));

        let selecting = ws.begin_region_selection();
        assert_eq!(
            selecting.overlays.get(&DisplayId::new("external")),
            Some(&OverlayPlan::Interactive {
                frame: Rect::new(-1920.0, -100.0, 1920.0, 1080.0),
                local_offset: Point::new(0.0, 0.0),
                show_border: false,
                selecting_region: true,
                is_region: false,
            })
        );

        let confirmed = ws.confirm_region(Rect::new(100.0, 80.0, 600.0, 400.0));
        assert_eq!(
            confirmed.overlays.get(&DisplayId::new("external")),
            Some(&OverlayPlan::Interactive {
                frame: Rect::new(-1820.0, -20.0, 600.0, 400.0),
                local_offset: Point::new(100.0, 80.0),
                show_border: true,
                selecting_region: false,
                is_region: true,
            })
        );

        // Cancel a subsequent selection restores the confirmed region, not Full.
        ws.begin_region_selection();
        let restored = ws.cancel_region_selection();
        assert_eq!(
            restored.overlays.get(&DisplayId::new("external")),
            confirmed.overlays.get(&DisplayId::new("external"))
        );
    }

    #[test]
    fn camera_preserves_regional_pass_through_and_hidden_marks() {
        let mut ws = Workspace::new(dual_displays());
        let id = DisplayId::new("external");
        ws.start_screen(Some(Point::new(-500.0, 200.0)));
        let area = Rect::new(100.0, 80.0, 600.0, 400.0);
        ws.begin_region_selection();
        ws.confirm_region(area);
        let interact = ws.set_screen_mode(ScreenMode::Interact);
        let clipped = OverlayPlan::PassThrough { frame: Rect::new(-1820.0, -20.0, 600.0, 400.0) };
        assert_eq!(interact.overlays[&id], clipped);
        assert_eq!(interact.active_region, Some(area));
        let camera = ws.set_capturing(&id, true).unwrap();
        assert!(camera.capturing && !camera.controls.visible);
        assert_eq!(ws.on_pointer_moved(Point::new(50.0, 50.0)).active_display.as_ref(), Some(&id));
        assert_eq!(ws.set_capturing(&id, false).unwrap(), interact);
        assert_eq!(ws.on_pointer_moved(Point::new(50.0, 50.0)).overlays[&id], clipped);
        ws.on_pointer_moved(Point::new(-500.0, 200.0));
        ws.toggle_content_hidden();
        let hidden = ws.set_capturing(&id, true).unwrap();
        assert_eq!(hidden.overlays[&id], OverlayPlan::Hidden);
        assert_eq!(hidden.active_region, Some(area));
        assert!(!ws.suspend(SuspendReason::SystemLock).capturing);
    }

    #[test]
    fn eye_toggle_hides_only_active_display_passes_through_and_restores_previous_mode() {
        let mut ws = Workspace::new(dual_displays());
        ws.start_screen(Some(Point::new(100.0, 100.0)));
        ws.set_display_has_marks(&DisplayId::new("primary"), true);
        ws.on_pointer_moved(Point::new(-100.0, 100.0));
        ws.set_display_has_marks(&DisplayId::new("external"), true);

        // Hide on external monitor: external hides & enters Interact; primary stays untouched in PassThrough.
        let hidden = ws.toggle_content_hidden();
        assert_eq!(hidden.overlays.get(&DisplayId::new("external")), Some(&OverlayPlan::Hidden));
        assert_eq!(
            hidden.overlays.get(&DisplayId::new("primary")),
            Some(&OverlayPlan::PassThrough {
                frame: Rect::new(0.0, 0.0, 1512.0, 982.0),
            })
        );
        assert_eq!(ws.display_session(&DisplayId::new("external")).unwrap().mode, ScreenMode::Interact);

        // Show restores previous Draw mode on external.
        let shown = ws.toggle_content_hidden();
        assert!(matches!(
            shown.overlays.get(&DisplayId::new("external")),
            Some(OverlayPlan::Interactive { show_border: true, .. })
        ));
    }

    #[test]
    fn choosing_draw_shows_hidden_marks_and_interact_keeps_them_hidden() {
        let mut ws = Workspace::new(dual_displays());
        let id = DisplayId::new("primary");
        ws.start_screen(Some(Point::new(100.0, 100.0)));
        ws.set_display_has_marks(&id, true);
        ws.toggle_content_hidden();
        assert_eq!(ws.set_screen_mode(ScreenMode::Interact).overlays[&id], OverlayPlan::Hidden);
        assert!(matches!(ws.set_screen_mode(ScreenMode::Draw).overlays[&id], OverlayPlan::Interactive { .. }));
    }

    #[test]
    fn a_covered_plan_leaves_no_window_and_the_session_shows_it_again() {
        let mut ws = Workspace::new(dual_displays());
        let id = DisplayId::new("primary");
        let shown = ws.start_screen(Some(Point::new(100.0, 100.0)));
        assert!(shown.takes_keyboard() && shown.controls.visible);
        let mut covered = shown.clone();
        covered.hide_windows();
        assert!(!covered.takes_keyboard() && !covered.controls.visible);
        assert_eq!(covered.overlays[&id], OverlayPlan::Hidden);
        assert_eq!(covered.board, BoardWindowPlan::Hidden);
        assert_eq!(ws.plan(false, None).overlays[&id], shown.overlays[&id]);
    }

    #[test]
    fn returning_from_another_screen_focuses_the_restored_board_display() {
        for floating in [true, false] {
            let mut ws = Workspace::new(dual_displays());
            let original = ws.open_board(Some(DisplayId::new("external")), floating);
            ws.start_screen(Some(Point::new(-500.0, 200.0)));
            let crossed = ws.on_pointer_moved(Point::new(200.0, 200.0));
            assert_eq!(crossed.focus_transferred_to, Some(DisplayId::new("primary")));

            let back = ws.switch_surface(Surface::Board, None);
            assert_eq!(back.board, original.board);
            assert_eq!(back.active_display, original.active_display);
            let raised = ws.open_board(Some(DisplayId::new("primary")), floating);
            assert_eq!(raised.active_display, original.active_display);
        }
    }

    #[test]
    fn floating_board_expands_restores_parks_on_screen_switch_and_reopens_preserved() {
        let mut ws = Workspace::new(dual_displays());
        let opened = ws.open_board(Some(DisplayId::new("primary")), true);
        let BoardWindowPlan::Visible { frame: initial, expanded: false, focused: true, .. } = opened.board else {
            panic!("expected floating board");
        };
        assert_eq!(initial, Rect::centered_fraction(Rect::new(0.0, 37.0, 1512.0, 900.0), 0.60, BOARD_MIN_WIDTH, BOARD_MIN_HEIGHT));

        // Drag floating board to external monitor (negative origin).
        let moved_rect = Rect::new(-1600.0, 100.0, 700.0, 500.0);
        let moved = ws.set_floating_board_frame(moved_rect);
        assert_eq!(moved.active_display, Some(DisplayId::new("external")));

        // Expand fills external display usable frame.
        let expanded = ws.toggle_board_expanded();
        assert_eq!(
            expanded.board,
            BoardWindowPlan::Visible {
                frame: Rect::new(-1920.0, -75.0, 1920.0, 1055.0),
                expanded: true,
                focused: true,
                content_hidden: false,
            }
        );

        // Switching to Screen parks the Board.
        let screen = ws.switch_surface(Surface::Screen, Some(Point::new(-500.0, 200.0)));
        assert_eq!(screen.board, BoardWindowPlan::Hidden);

        // Switching back restores Expanded, and toggling restores moved_rect.
        let back = ws.switch_surface(Surface::Board, None);
        assert_eq!(back.board, expanded.board);
        let restored = ws.toggle_board_expanded();
        assert_eq!(
            restored.board,
            BoardWindowPlan::Visible {
                frame: moved_rect,
                expanded: false,
                focused: true,
                content_hidden: false,
            }
        );
    }

    #[test]
    fn global_shortcut_cycles_idle_draw_interact_suspend_and_resume() {
        let mut ws = Workspace::new(dual_displays());
        let p = Some(Point::new(100.0, 100.0));

        // Idle -> Start Screen in Draw.
        let s1 = ws.on_global_shortcut(p);
        assert_eq!(s1.workspace_state, WorkspaceState::Active);
        assert_eq!(s1.controls.screen_mode, ScreenMode::Draw);

        // Screen keeps its marks and controls visible while passing clicks through.
        let interact = ws.on_global_shortcut(p);
        assert_eq!(interact.workspace_state, WorkspaceState::Active);
        assert_eq!(interact.controls.screen_mode, ScreenMode::Interact);
        assert!(interact.controls.visible);
        assert!(interact.restore_previous_app);
        assert!(ws.shortcut_resumes_drawing());

        // Cursor/Interact -> Reactivate Draw.
        let s2 = ws.on_global_shortcut(p);
        assert_eq!(s2.workspace_state, WorkspaceState::Active);
        assert_eq!(s2.controls.screen_mode, ScreenMode::Draw);

        assert!(!s2.restore_previous_app);
        assert!(!ws.shortcut_resumes_drawing());

        // Resuming a suspended Screen restores its separate native controls.
        ws.suspend(SuspendReason::User);
        let resumed = ws.on_global_shortcut(p);
        assert_eq!(resumed.workspace_state, WorkspaceState::Active);
        assert!(resumed.controls.visible);

        // Board -> Suspend + restore prior app.
        ws.open_board(None, false);
        let s3 = ws.on_global_shortcut(p);
        assert_eq!(s3.workspace_state, WorkspaceState::Suspended);
        assert!(s3.restore_previous_app);
        assert!(!s3.controls.visible);

        // Suspended -> Resume restoring visibility.
        let s4 = ws.on_global_shortcut(p);
        assert_eq!(s4.workspace_state, WorkspaceState::Active);
        assert!(matches!(s4.board, BoardWindowPlan::Visible { .. }));
        assert!(!s4.controls.visible);
    }

    #[test]
    fn crossing_to_another_display_never_turns_cursor_mode_into_drawing() {
        let (primary, external) = (DisplayId::new("primary"), DisplayId::new("external"));
        let (on_primary, on_external) = (Point::new(200.0, 200.0), Point::new(-500.0, 200.0));
        let mut ws = Workspace::new(dual_displays());
        // Drawing goes with the pointer to a display visited for the first time.
        ws.start_screen(Some(on_primary));
        let drawing = ws.on_pointer_moved(on_external);
        assert!(matches!(drawing.overlays[&external], OverlayPlan::Interactive { .. }));
        assert!(!drawing.restore_previous_app);
        // Cursor mode holds on the way back, though that display was left in Draw.
        ws.set_screen_mode(ScreenMode::Interact);
        let back = ws.on_pointer_moved(on_primary);
        assert!(matches!(back.overlays[&primary], OverlayPlan::PassThrough { .. }));
        assert_eq!(back.controls.screen_mode, ScreenMode::Interact);

        // And it holds on a display never visited.
        let mut ws = Workspace::new(dual_displays());
        ws.start_screen(Some(on_primary));
        ws.set_screen_mode(ScreenMode::Interact);
        let fresh = ws.on_pointer_moved(on_external);
        assert!(matches!(fresh.overlays[&external], OverlayPlan::PassThrough { .. }));
        // Drawing here and crossing to the display in cursor mode keeps that display in cursor mode.
        ws.set_screen_mode(ScreenMode::Draw);
        let crossed = ws.on_pointer_moved(on_primary);
        assert!(matches!(crossed.overlays[&primary], OverlayPlan::PassThrough { .. }));
        assert!(crossed.restore_previous_app, "the overlay left behind no longer needs the keyboard");
    }

    #[test]
    fn every_change_from_drawing_to_cursor_mode_returns_the_keyboard() {
        let mut ws = Workspace::new(dual_displays());
        let id = DisplayId::new("primary");
        ws.start_screen(Some(Point::new(200.0, 200.0)));
        assert!(ws.set_screen_mode(ScreenMode::Interact).restore_previous_app);
        assert!(!ws.set_screen_mode(ScreenMode::Interact).restore_previous_app, "nothing changed");
        assert!(!ws.set_capturing(&id, true).unwrap().restore_previous_app);
        assert!(ws.set_capturing(&id, false).unwrap().restore_previous_app);
        assert!(!ws.set_screen_mode(ScreenMode::Draw).restore_previous_app);
        assert!(ws.toggle_content_hidden().restore_previous_app, "hidden marks pass input through");
        assert!(!ws.toggle_content_hidden().restore_previous_app);
    }

    #[test]
    fn finishing_shows_the_toolbar_again() {
        for finish in [Workspace::finish_screen, Workspace::finish_all] {
            let mut ws = Workspace::new(dual_displays());
            ws.start_screen(None);
            assert!(!ws.toggle_toolbar_hidden().controls.visible);
            finish(&mut ws);
            assert!(ws.start_screen(None).controls.visible);
        }
    }

    #[test]
    fn after_an_unplug_the_strip_says_cursor_and_the_first_action_draws() {
        let primary = DisplayId::new("primary");
        let mut unplugged = Workspace::new(dual_displays());
        unplugged.start_screen(Some(Point::new(-500.0, 200.0)));
        let plan = unplugged.on_displays_changed(vec![dual_displays()[0].clone()]);
        assert_eq!(plan.controls.screen_mode, ScreenMode::Interact);
        assert!(plan.controls.visible && plan.restore_previous_app);
        let actions: [fn(&mut Workspace) -> HostPlan; 3] = [
            |ws| ws.on_global_shortcut(None),
            Workspace::toggle_content_hidden,
            |ws| ws.set_screen_mode(ScreenMode::Draw),
        ];
        for act in actions {
            let mut ws = unplugged.clone();
            let plan = act(&mut ws);
            assert!(matches!(plan.overlays[&primary], OverlayPlan::Interactive { .. }));
            assert_eq!(plan.controls.screen_mode, ScreenMode::Draw);
        }
    }

    #[test]
    fn deleting_the_open_board_closes_its_window_and_keeps_screen_marks() {
        let mut ws = Workspace::new(dual_displays());
        ws.open_board(None, true);
        let closed = ws.close_board();
        assert_eq!(closed.board, BoardWindowPlan::Hidden);
        assert_eq!(closed.workspace_state, WorkspaceState::Idle);
        assert!(!closed.restore_previous_app, "the person is in the window that deleted it");

        // With marks on a screen the session goes on, passing input through.
        let id = DisplayId::new("primary");
        ws.start_screen(Some(Point::new(200.0, 200.0)));
        ws.set_display_has_marks(&id, true);
        ws.open_board(None, true);
        let kept = ws.close_board();
        assert_eq!(kept.board, BoardWindowPlan::Hidden);
        assert!(ws.any_screen_marks() && kept.controls.visible);
        assert!(matches!(kept.overlays[&id], OverlayPlan::PassThrough { .. }));
        // A parked board leaves the drawing as it is.
        ws.open_board(None, true);
        ws.start_screen(Some(Point::new(200.0, 200.0)));
        let drawing = ws.close_board();
        assert!(matches!(drawing.overlays[&id], OverlayPlan::Interactive { .. }));
        let finished = ws.finish_screen();
        assert_eq!((finished.workspace_state, finished.board), (WorkspaceState::Idle, BoardWindowPlan::Hidden));
    }

    #[test]
    fn an_overlay_page_that_dies_never_keeps_the_clicks() {
        let mut ws = Workspace::new(dual_displays());
        let id = DisplayId::new("primary");
        ws.start_screen(Some(Point::new(200.0, 200.0)));
        ws.set_display_has_marks(&id, true);
        ws.begin_stroke(StrokeOwner::Screen { display_id: id.clone() });
        ws.set_capturing(&id, true);
        let plan = ws.on_overlay_lost(&id);
        assert!(!plan.capturing && plan.restore_previous_app && plan.controls.visible);
        assert!(matches!(plan.overlays[&id], OverlayPlan::PassThrough { .. }));
        assert!(!ws.any_screen_marks());
        assert!(matches!(ws.set_screen_mode(ScreenMode::Draw).overlays[&id], OverlayPlan::Interactive { .. }));
    }

    #[test]
    fn unplug_retains_marks_in_memory_without_revealing_and_reassigns_with_aspect_fit() {
        let mut ws = Workspace::new(dual_displays());
        ws.start_screen(Some(Point::new(-500.0, 200.0)));
        ws.set_display_has_marks(&DisplayId::new("external"), true);

        // Unplug external monitor.
        let only_primary = vec![dual_displays()[0].clone()];
        let after_unplug = ws.on_displays_changed(only_primary);
        assert_eq!(after_unplug.active_display, Some(DisplayId::new("primary")));
        // External work stays in memory only, not shown on primary.
        assert_eq!(ws.disconnected_sessions_with_marks().len(), 1);
        assert_eq!(after_unplug.overlays.get(&DisplayId::new("primary")), Some(&OverlayPlan::Hidden));

        // Explicit reassignment computes aspect-fit transform into primary.
        let reassigned = ws
            .prepare_reassignment(&DisplayId::new("external"), &DisplayId::new("primary"))
            .expect("reassignment");
        assert_eq!(reassigned.to_display, DisplayId::new("primary"));
        assert!(reassigned.transform.scale > 0.0 && reassigned.transform.scale < 1.0);
        assert_eq!(ws.disconnected_sessions_with_marks()[0].name, "Studio Left");
        let mut reconnected = ws.clone();
        reconnected.on_displays_changed(dual_displays());
        assert!(reconnected.confirm_reassignment(&reassigned).is_none());
        assert!(reconnected.display_session(&reassigned.from_display).unwrap().has_marks);

        ws.confirm_reassignment(&reassigned).expect("committed by receiving editor");
        assert!(ws.confirm_reassignment(&reassigned).is_none());
        assert!(ws.disconnected_sessions_with_marks().is_empty());
        assert!(ws.display_session(&DisplayId::new("primary")).unwrap().has_marks);
    }

    #[test]
    fn system_lock_or_sleep_hides_immediately_and_never_auto_restores_on_display_change() {
        let mut ws = Workspace::new(dual_displays());
        ws.open_board(Some(DisplayId::new("primary")), true);

        let locked = ws.suspend(SuspendReason::SystemLock);
        assert_eq!(locked.workspace_state, WorkspaceState::Suspended);
        assert_eq!(locked.board, BoardWindowPlan::Hidden);
        assert!(!locked.controls.visible);
        assert!(!locked.restore_previous_app);

        // Display change while locked/suspended must never auto-restore visibility.
        let changed = ws.on_displays_changed(dual_displays());
        assert_eq!(changed.workspace_state, WorkspaceState::Suspended);
        assert_eq!(changed.board, BoardWindowPlan::Hidden);
        assert!(!changed.controls.visible);
    }

    #[test]
    fn finish_screen_drops_temporary_layers_while_preserving_board() {
        let mut ws = Workspace::new(dual_displays());
        ws.open_board(Some(DisplayId::new("primary")), true);
        ws.start_screen(Some(Point::new(100.0, 100.0)));
        ws.set_display_has_marks(&DisplayId::new("primary"), true);
        assert!(ws.any_screen_marks());

        let finished = ws.finish_screen();
        assert!(!ws.any_screen_marks());
        assert_eq!(finished.active_surface, Surface::Board);
        assert!(matches!(finished.board, BoardWindowPlan::Visible { .. }));
    }

    #[test]
    fn wire_json_uses_camel_case_fields_for_all_tagged_enums() {
        let mut ws = Workspace::new(dual_displays());
        let screen_plan = ws.start_screen(Some(Point::new(100.0, 100.0)));
        let v = serde_json::to_value(&screen_plan).expect("serialize screen plan");
        let overlay = &v["overlays"]["primary"];
        assert_eq!(overlay["mode"], "interactive");
        assert!(overlay.get("localOffset").is_some(), "expected camelCase localOffset, got {overlay}");
        assert!(overlay.get("showBorder").is_some(), "expected camelCase showBorder, got {overlay}");
        assert!(overlay.get("selectingRegion").is_some(), "expected camelCase selectingRegion, got {overlay}");
        assert!(overlay.get("isRegion").is_some(), "expected camelCase isRegion, got {overlay}");

        let board_plan = ws.open_board(Some(DisplayId::new("primary")), false);
        let bv = serde_json::to_value(&board_plan).expect("serialize board plan");
        assert_eq!(bv["board"]["kind"], "visible");
        assert!(bv["board"].get("contentHidden").is_some(), "expected camelCase contentHidden, got {}", bv["board"]);

        let owner: StrokeOwner =
            serde_json::from_str(r#"{"surface":"screen","displayId":"display-1"}"#).expect("deserialize StrokeOwner");
        assert_eq!(owner, StrokeOwner::Screen { display_id: DisplayId::new("display-1") });
    }
}
