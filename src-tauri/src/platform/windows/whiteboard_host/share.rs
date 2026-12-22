//! The share window of Windows, over a window of Boards. The picture stays in memory: no file of it is written.

use super::{under_bar, FAILED, UNDER_BAR};
use crate::platform::Code;
use std::{cell::RefCell, sync::mpsc, time::Duration};
use windows::{
    ApplicationModel::DataTransfer::{DataRequestedEventArgs, DataTransferManager},
    Foundation::TypedEventHandler,
    Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference},
    Win32::{Foundation::HWND, UI::Shell::IDataTransferManagerInterop},
};
use windows_sys::Win32::UI::{Shell::GetWindowSubclass, WindowsAndMessaging::GetForegroundWindow};

thread_local! {
    /// Who answers the last share. It goes when the next one starts, so only one gives a picture.
    static ANSWERS: RefCell<Option<(DataTransferManager, i64)>> = const { RefCell::new(None) };
}

fn stream(bytes: &[u8]) -> windows::core::Result<InMemoryRandomAccessStream> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(bytes)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    Ok(stream)
}

/// The overlay or the board, when it has the keyboard.
fn front() -> Option<HWND> {
    let mut data = 0;
    // SAFETY: `data` outlives the call.
    unsafe {
        let window = GetForegroundWindow();
        (GetWindowSubclass(window, Some(under_bar), UNDER_BAR, &mut data) != 0).then_some(HWND(window))
    }
}

fn present(window: HWND, picture: InMemoryRandomAccessStream) -> windows::core::Result<()> {
    let share: IDataTransferManagerInterop = windows::core::factory::<DataTransferManager, _>()?;
    ANSWERS.with_borrow_mut(|last| {
        if let Some((manager, token)) = last.take() {
            let _ = manager.RemoveDataRequested(token);
        }
        // SAFETY: the window is alive, and this is its thread.
        let manager: DataTransferManager = unsafe { share.GetForWindow(window) }?;
        let token = manager.DataRequested(&TypedEventHandler::new(move |_, asked: windows::core::Ref<DataRequestedEventArgs>| {
            let data = asked.ok()?.Request()?.Data()?;
            data.Properties()?.SetTitle(&"Lazy Worker".into())?;
            data.SetBitmap(&RandomAccessStreamReference::CreateFromStream(&picture)?)
        }))?;
        *last = Some((manager, token));
        windows::core::Result::Ok(())
    })?;
    // SAFETY: as above.
    unsafe { share.ShowShareUIForWindow(window) }
}

pub fn open(app: &tauri::AppHandle, bytes: Vec<u8>) -> Result<(), Code> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("badRequest");
    }
    let picture = stream(&bytes).map_err(|_| FAILED)?;
    let (answer, answered) = mpsc::channel();
    app.run_on_main_thread(move || {
        let shown = front().ok_or(FAILED).and_then(|window| present(window, picture).map_err(|_| FAILED));
        let _ = answer.send(shown);
    })
    .map_err(|_| FAILED)?;
    answered.recv_timeout(Duration::from_secs(5)).map_err(|_| FAILED)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_to_share_is_whole_and_read_from_its_start() {
        let picture = stream(&[7; 5000]).unwrap();
        assert_eq!((picture.Size().unwrap(), picture.Position().unwrap()), (5000, 0));
    }
}
