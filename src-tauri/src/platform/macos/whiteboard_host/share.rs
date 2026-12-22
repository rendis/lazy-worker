//! AppKit retains the in-memory image for the chosen service. No temporary plaintext file.
use super::{BoardPanel, OverlayPanel, FAILED};
use crate::platform::Code;
use objc2::{
    define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, ProtocolObject},
    AnyThread, ClassType, MainThreadMarker,
};
use objc2_app_kit::{
    NSApplication, NSImage, NSSharingService, NSSharingServicePicker,
    NSSharingServicePickerDelegate,
};
use objc2_foundation::{NSArray, NSData, NSObject, NSObjectProtocol, NSRect, NSRectEdge, NSSize};
use std::{cell::RefCell, sync::mpsc, time::Duration};

type Pending = (Retained<NSSharingServicePicker>, Retained<Delegate>);
thread_local! {
    // The picker's delegate property is weak. Release both on either choice or dismissal.
    static ACTIVE: RefCell<Option<Pending>> = const { RefCell::new(None) };
}

define_class!(
    // SAFETY: Stateless NSObject delegate, invoked by the AppKit picker on the UI thread.
    #[unsafe(super(NSObject))]
    #[name = "LazyWorkerWhiteboardShareDelegate"]
    struct Delegate;
    unsafe impl NSObjectProtocol for Delegate {}
    unsafe impl NSSharingServicePickerDelegate for Delegate {
        #[unsafe(method(sharingServicePicker:didChooseSharingService:))]
        fn did_choose(&self, _: &NSSharingServicePicker, _: Option<&NSSharingService>) {
            ACTIVE.with(|slot| slot.take());
        }
    }
);

fn picker(bytes: &[u8]) -> Result<Pending, Code> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("badRequest");
    }
    let image =
        NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(bytes)).ok_or("badRequest")?;
    let items = NSArray::<AnyObject>::from_slice(&[&image]);
    // SAFETY: The only item is an NSImage conforming to NSPasteboardWriting.
    let picker =
        unsafe { NSSharingServicePicker::initWithItems(NSSharingServicePicker::alloc(), &items) };
    let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(), init] };
    picker.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    Ok((picker, delegate))
}

fn present(bytes: &[u8], ack: &mpsc::Sender<Result<(), Code>>) -> Result<(), Code> {
    let marker = MainThreadMarker::new().ok_or(FAILED)?;
    let win = NSApplication::sharedApplication(marker)
        .keyWindow()
        .ok_or(FAILED)?;
    if !(win.isKindOfClass(BoardPanel::class()) || win.isKindOfClass(OverlayPanel::class()))
        || !win.isVisible()
    {
        return Err(FAILED);
    }
    let view = win.contentView().ok_or(FAILED)?;
    if ACTIVE.with(|slot| slot.borrow().is_some()) {
        return Err("sharePending");
    }
    let (picker, delegate) = picker(bytes)?;
    let point = view.convertPoint_fromView(win.mouseLocationOutsideOfEventStream(), None);
    let rect = NSRect::new(point, NSSize::new(1., 1.));
    // AppKit can enter a nested event loop until dismissal. Acknowledge before that.
    ack.send(Ok(())).map_err(|_| FAILED)?;
    ACTIVE.with(|slot| slot.replace(Some((picker.clone(), delegate))));
    picker.showRelativeToRect_ofView_preferredEdge(rect, &view, NSRectEdge::MaxY);
    Ok(())
}

pub(super) fn open(app: &tauri::AppHandle, bytes: Vec<u8>) -> Result<(), Code> {
    let (tx, rx) = mpsc::channel();
    app.run_on_main_thread(move || {
        if let Err(err) = present(&bytes, &tx) {
            let _ = tx.send(Err(err));
        }
    })
    .map_err(|_| FAILED)?;
    rx.recv_timeout(Duration::from_secs(5))
        .map_err(|_| FAILED)?
}
