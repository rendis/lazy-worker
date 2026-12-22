//! Recording fake of `WhiteboardHost` for deterministic tests without touching AppKit or real displays.

use super::Calls;
use crate::platform::{
    whiteboard_host::{DisplayGeometry, HostEvent, HostWatch, OverlayInputMode, PointerPosition, WhiteboardHost},
    Code, Frame, Look, Native,
};
use std::sync::Mutex;

#[allow(dead_code)] // Recorded calls are read by upcoming Whiteboard host integration tests.
#[derive(Clone, Debug, PartialEq)]
pub enum WhiteboardHostCall {
    RememberPreviousApp,
    RestorePreviousApp,
    ForgetPreviousApp,
    DressOverlay,
    ConfigureOverlay { frame: Frame, mode: OverlayInputMode },
    DressControls,
    ConfigureControls { frame: Frame, visible: bool },
    DressBoard,
    ConfigureBoard { frame: Frame, visible: bool, focus: bool },
    Restore,
}

type HostListener = Box<dyn Fn(HostEvent) + Send + Sync>;

pub struct WhiteboardHostFake {
    pub displays: Mutex<Vec<DisplayGeometry>>,
    pub pointer: Mutex<Option<PointerPosition>>,
    pub calls: Calls<WhiteboardHostCall>,
    listeners: Mutex<Vec<HostListener>>,
}

impl Default for WhiteboardHostFake {
    fn default() -> Self {
        Self {
            displays: Mutex::new(vec![DisplayGeometry {
                id: "display-1".into(),
                name: "Primary".into(),
                x: 0.0,
                y: 0.0,
                width: 1512.0,
                height: 982.0,
                visible_x: 0.0,
                visible_y: 37.0,
                visible_width: 1512.0,
                visible_height: 900.0,
                scale: 2.0,
                primary: true,
            }]),
            pointer: Mutex::new(Some(PointerPosition { x: 200.0, y: 200.0 })),
            calls: Calls::default(),
            listeners: Mutex::default(),
        }
    }
}

impl WhiteboardHostFake {
    pub fn emit(&self, event: HostEvent) {
        if let Ok(list) = self.listeners.lock() {
            for listener in list.iter() {
                listener(event);
            }
        }
    }
}

struct FakeWatch;
impl HostWatch for FakeWatch {}

impl WhiteboardHost for WhiteboardHostFake {
    fn is_main_thread(&self) -> bool {
        true
    }

    fn displays(&self) -> Vec<DisplayGeometry> {
        self.displays.lock().unwrap().clone()
    }

    fn pointer_location(&self) -> Option<PointerPosition> {
        *self.pointer.lock().unwrap()
    }

    fn remember_previous_app(&self) {
        self.calls.push(WhiteboardHostCall::RememberPreviousApp);
    }

    fn restore_previous_app(&self) {
        self.calls.push(WhiteboardHostCall::RestorePreviousApp);
    }

    fn forget_previous_app(&self) {
        self.calls.push(WhiteboardHostCall::ForgetPreviousApp);
    }

    fn dress_overlay(&self, _: Native) -> Result<(), Code> {
        self.calls.push(WhiteboardHostCall::DressOverlay);
        Ok(())
    }

    fn configure_overlay(&self, _: Native, frame: Frame, mode: OverlayInputMode) -> Result<(), Code> {
        self.calls.push(WhiteboardHostCall::ConfigureOverlay { frame, mode });
        Ok(())
    }

    fn dress_controls(&self, _: Native) -> Result<Look, Code> {
        self.calls.push(WhiteboardHostCall::DressControls);
        Ok(Look::Glass)
    }

    fn configure_controls(&self, _: Native, frame: Frame, visible: bool) -> Result<(), Code> {
        self.calls.push(WhiteboardHostCall::ConfigureControls { frame, visible });
        Ok(())
    }

    fn dress_board(&self, _: Native) -> Result<Look, Code> {
        self.calls.push(WhiteboardHostCall::DressBoard);
        Ok(Look::Glass)
    }

    fn configure_board(&self, _: Native, frame: Frame, visible: bool, focus: bool) -> Result<(), Code> {
        self.calls.push(WhiteboardHostCall::ConfigureBoard { frame, visible, focus });
        Ok(())
    }

    fn restore(&self, _: Native) -> Result<(), Code> {
        self.calls.push(WhiteboardHostCall::Restore);
        Ok(())
    }

    fn watch(&self, on_event: Box<dyn Fn(HostEvent) + Send + Sync>) -> Result<Box<dyn HostWatch>, Code> {
        self.listeners.lock().unwrap().push(on_event);
        Ok(Box::new(FakeWatch))
    }

    fn share_png(&self, _: &tauri::AppHandle, _: Vec<u8>) -> Result<(), Code> {
        Ok(())
    }

    fn capture_rect_png(&self, _: Frame) -> Result<Vec<u8>, Code> {
        Ok(vec![
            0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a,
            0x00, 0x00, 0x00, 0x0d, b'I', b'H', b'D', b'R',
            0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
            0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89,
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    #[test]
    fn fake_host_records_calls_and_delivers_events() {
        let host = WhiteboardHostFake::default();
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        let _watch = host
            .watch(Box::new(move |event| {
                if event == HostEvent::ScreenLocked {
                    counter.fetch_add(1, Ordering::SeqCst);
                }
            }))
            .unwrap();
        host.remember_previous_app();
        host.restore_previous_app();
        host.emit(HostEvent::ScreenLocked);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(
            host.calls.all(),
            vec![
                WhiteboardHostCall::RememberPreviousApp,
                WhiteboardHostCall::RestorePreviousApp,
            ]
        );
    }
}
