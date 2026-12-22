//! The processes of WebView2 behind the windows. One that ends leaves an error page, or a window that draws nothing.

use tauri::{plugin, Builder, Webview, Wry};
use webview2_com::{
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PROCESS_FAILED_KIND, COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
    },
    ProcessFailedEventHandler,
};

/// WebView2 brings every other process back by itself.
pub fn watch(builder: Builder<Wry>, page_ended: fn(&Webview), engine_ended: fn(&tauri::AppHandle)) -> Builder<Wry> {
    let watch = plugin::Builder::<Wry>::new("web-process").on_webview_ready(move |webview| {
        let ended = webview.clone();
        let _ = webview.with_webview(move |native| {
            let handler = ProcessFailedEventHandler::create(Box::new(move |_, failure| {
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                if let Some(failure) = failure {
                    // SAFETY: `kind` outlives the call that fills it.
                    unsafe { failure.ProcessFailedKind(&mut kind)? };
                    if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED {
                        page_ended(&ended);
                    } else if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
                        engine_ended(tauri::Manager::app_handle(&ended));
                    }
                }
                Ok(())
            }));
            let mut token = 0;
            // SAFETY: the closure runs on the thread of this webview, which is alive. WebView2 keeps the handler.
            let _ = unsafe { native.controller().CoreWebView2().and_then(|view| view.add_ProcessFailed(&handler, &mut token)) };
        });
    });
    builder.plugin(watch.build())
}
