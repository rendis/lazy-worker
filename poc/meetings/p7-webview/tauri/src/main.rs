//! P7 step 2: the same test as the Swift app, in a Tauri 2 window.
//! Usage (through run.sh): P7Tauri.app/Contents/MacOS/p7-tauri <config.json>
//! The window uses `incognito` for the ephemeral mode and serves the page and the picture from
//! memory through `register_asynchronous_uri_scheme_protocol("lwmeet", …)`.
use objc2::{msg_send, runtime::AnyObject};
use serde_json::{json, Map, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{http, Manager, WebviewUrl, WebviewWindowBuilder};

#[derive(serde::Deserialize)]
struct Config {
    mode: String,
    restorable: bool,
    close: bool,
    title: String,
    page: String,
    png: String,
    report: String,
}

fn response(body: Vec<u8>, mime: &str) -> http::Response<Vec<u8>> {
    http::Response::builder()
        .header(http::header::CONTENT_TYPE, mime)
        .header(http::header::CACHE_CONTROL, "max-age=3600")
        .body(body)
        .unwrap()
}

fn main() {
    let path = std::env::args().nth(1).expect("config path");
    let cfg: Arc<Config> = Arc::new(serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap());
    // Read once into memory, as the app would after decrypting from the vault.
    let page = Arc::new(std::fs::read(&cfg.page).unwrap());
    let png = Arc::new(std::fs::read(&cfg.png).unwrap());
    let report = Arc::new(Mutex::new(Map::new()));
    {
        let mut r = report.lock().unwrap();
        r.insert("mode".into(), json!(cfg.mode));
        r.insert("restorable".into(), json!(cfg.restorable));
        r.insert("close".into(), json!(cfg.close));
        r.insert("served".into(), json!([]));
    }

    let (pcfg, preport) = (cfg.clone(), report.clone());
    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("lwmeet", move |ctx, request, responder| {
            let path = request.uri().path().to_string();
            if let Some(Value::Array(s)) = preport.lock().unwrap().get_mut("served") {
                s.push(json!(path));
            }
            match path.as_str() {
                "/index.html" => responder.respond(response(page.to_vec(), "text/html; charset=utf-8")),
                "/pic.png" => responder.respond(response(png.to_vec(), "image/png")),
                "/report" => {
                    let page_report = String::from_utf8_lossy(request.body()).to_string();
                    preport.lock().unwrap().insert("page".into(), json!(page_report));
                    responder.respond(response(b"ok".to_vec(), "text/plain"));
                    let (app, cfg, report) = (ctx.app_handle().clone(), pcfg.clone(), preport.clone());
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(500));
                        // Write first: Tauri quits by itself when its last window closes.
                        let text = serde_json::to_vec_pretty(&Value::Object(report.lock().unwrap().clone())).unwrap();
                        std::fs::write(&cfg.report, text).unwrap();
                        if cfg.close {
                            if let Some(w) = app.get_webview_window("meeting") {
                                let _ = w.close();
                            }
                        }
                        std::thread::sleep(Duration::from_millis(if cfg.close { 1500 } else { 6000 }));
                        app.exit(0);
                    });
                }
                _ => responder.respond(http::Response::builder().status(404).body(Vec::new()).unwrap()),
            }
        })
        .setup(move |app| {
            let window = WebviewWindowBuilder::new(
                app,
                "meeting",
                WebviewUrl::CustomProtocol("lwmeet://localhost/index.html".parse().unwrap()),
            )
            .title(&cfg.title)
            .inner_size(720.0, 520.0)
            .incognito(cfg.mode == "ephemeral")
            .build()?;
            let (restorable, report) = (cfg.restorable, report.clone());
            window.with_webview(move |pw| unsafe {
                let web = &*(pw.inner() as *mut AnyObject);
                let config: *mut AnyObject = msg_send![web, configuration];
                let store: *mut AnyObject = msg_send![&*config, websiteDataStore];
                let persistent: bool = msg_send![&*store, isPersistent];
                let win = &*(pw.ns_window() as *mut AnyObject);
                let _: () = msg_send![win, setRestorable: restorable];
                let is_restorable: bool = msg_send![win, isRestorable];
                let mut r = report.lock().unwrap();
                r.insert("isPersistent".into(), json!(persistent));
                r.insert("isRestorable".into(), json!(is_restorable));
            })?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("tauri run");
}
