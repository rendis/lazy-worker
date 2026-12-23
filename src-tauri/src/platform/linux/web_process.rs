//! The processes of WebKitGTK behind the windows: one for each page. One that ends leaves an empty window.

use tauri::{plugin, AppHandle, Builder, Webview, Wry};
use gtk::prelude::*;
use webkit2gtk::{FileChooserRequestExt, WebViewExt};

/// WebKitGTK brings the processes that the pages share back by itself.
pub fn watch(builder: Builder<Wry>, page_ended: fn(&Webview), _: fn(&AppHandle)) -> Builder<Wry> {
    let watch = plugin::Builder::<Wry>::new("web-process").on_webview_ready(move |webview| {
        let ended = webview.clone();
        let _ = webview.with_webview(move |native| {
            native.inner().connect_web_process_terminated(move |_, _| page_ended(&ended));
            // WebKitGTK gives the kinds of file no name, and the picker of the desktop shows one: "PNG, JPEG".
            native.inner().connect_run_file_chooser(|_, request| {
                if let Some(kinds) = request.mime_types_filter() {
                    let names: Vec<String> = request.mime_types().iter().map(|kind| kind.rsplit('/').next().unwrap_or(kind).to_uppercase()).collect();
                    kinds.set_name(Some(&names.join(", ")));
                }
                false
            });
        });
    });
    builder.plugin(watch.build())
}
