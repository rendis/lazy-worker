//! The processes of WebKitGTK behind the windows: one for each page. One that ends leaves an empty window.

use tauri::{plugin, AppHandle, Builder, Webview, Wry};
use webkit2gtk::WebViewExt;

/// WebKitGTK brings the processes that the pages share back by itself.
pub fn watch(builder: Builder<Wry>, page_ended: fn(&Webview), _: fn(&AppHandle)) -> Builder<Wry> {
    let watch = plugin::Builder::<Wry>::new("web-process").on_webview_ready(move |webview| {
        let ended = webview.clone();
        let _ = webview.with_webview(move |native| {
            native.inner().connect_web_process_terminated(move |_, _| page_ended(&ended));
        });
    });
    builder.plugin(watch.build())
}
