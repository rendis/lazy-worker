//! The window that controls one device. It is the same interface as the panel, and every
//! request it sends goes to that device. Its label says which device, and Rust decides by the
//! label alone.

use tauri::{utils::config::Color, AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

/// The label of the window of a device.
pub fn label(id: &str) -> String {
    format!("remote-{id}")
}

/// The name as one query value: every byte that is not a letter or a digit becomes `%XX`.
pub(crate) fn percent_encode(text: &str) -> String {
    text.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

/// Opens the window of a device that this one controls, or brings the open one forward.
pub fn open(app: &AppHandle, id: &str) -> Result<(), &'static str> {
    use super::{identity::DeviceId, service::Service};

    DeviceId::parse(id)?;
    if !app.state::<crate::platform::System>().capabilities.device_windows {
        return Err("unsupported");
    }
    let device = app
        .state::<Service>()
        .device(id)
        .ok_or("notPermitted")?;
    let label = label(id);
    if let Some(window) = app.get_webview_window(&label) {
        return crate::reveal::show(&window).map_err(|_| "remoteWindowFailed");
    }
    // The panel as each system has it, with its size, its smallest size and its title bar. `panel::adopt` does the rest:
    // it resizes and zooms as the panel does, and the devices share one saved size.
    let mut config = app.config().app.windows.iter().find(|window| window.label == "main").ok_or("remoteWindowFailed")?.clone();
    config.url = WebviewUrl::App(format!("index.html?remote={id}&name={}", percent_encode(&device.name)).into());
    config.title = format!("{} — Lazy Worker", device.name);
    config.label.clone_from(&label);
    if config.transparent {
        config.background_color = Some(Color(0, 0, 0, 0));
    }
    // The window is made hidden and shows once its page has painted.
    crate::reveal::created(app, &label);
    let window = WebviewWindowBuilder::from_config(app, &config).and_then(WebviewWindowBuilder::build).map_err(|_| "remoteWindowFailed")?;
    crate::panel::adopt(&window, crate::panel::size_path(app, "device-window.json"), false)
        .map_err(|_| "remoteWindowFailed")?;
    // After the saved size, so the window is centered at its own size.
    window.center().map_err(|_| "remoteWindowFailed")
}

/// Closes the window of a device, when there is one.
pub fn close(app: &AppHandle, id: &str) {
    if let Some(window) = app.get_webview_window(&label(id)) {
        let _ = window.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_becomes_one_safe_query_value() {
        assert_eq!(percent_encode("Mac mini"), "Mac%20mini");
        assert_eq!(percent_encode("a&b=c#d"), "a%26b%3Dc%23d");
        assert_eq!(percent_encode("é"), "%C3%A9");
    }

    #[test]
    fn the_label_is_the_prefix_and_the_id() {
        let id = "0123456789abcdef0123456789abcdef";
        assert_eq!(label(id), format!("remote-{id}"));
    }
}
