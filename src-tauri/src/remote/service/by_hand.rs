//! This device without its window, to try a pairing with another system by hand: the real service in a folder of its own,
//! told what to do by one JSON line at a time. See "Two systems by hand" in `docs/agents/remote-and-devices.md`.

use super::*;
use serde_json::json;
use std::{io::BufRead, sync::Weak};

/// The app socket of this device: it answers `ssh` for the key, and refuses the rest.
struct Socketed(Arc<std::sync::OnceLock<Weak<Service>>>);

impl Handler for Socketed {
    fn handle(&self, _: Origin, _: Request) -> Result<Value, &'static str> {
        Err("notPermitted")
    }

    /// The servers of the test run as this user.
    fn confirms(&self, caller: Option<&crate::remote::askpass::Caller>, claim: crate::remote::askpass::Claim) -> Result<(), &'static str> {
        crate::remote::askpass::check_under(caller, claim, &crate::platform::this_user())
    }

    fn askpass(&self, caller: Option<&crate::remote::askpass::Caller>, prompt: &str) -> Result<crate::remote::device_key::Secret, &'static str> {
        self.0.get().and_then(Weak::upgrade).ok_or("askpassNoKey")?.askpass(caller, prompt)
    }

    fn attach(&self, peer: &str, token: &str) -> Result<StreamServe, &'static str> {
        self.0.get().and_then(Weak::upgrade).ok_or("shellUnavailable")?.attach(peer, token)
    }
}

/// A device that dials keeps the link of each one that controls it, and shares nothing else.
struct Held(Weak<Service>);

impl crate::remote::hub::HubServices for Held {
    fn wanted(&self) -> std::collections::HashMap<String, crate::remote::hub::Wanted> {
        let held = self.0.upgrade().map(|service| service.controllers_to_hold()).unwrap_or_default();
        held.into_iter()
            .map(|id| (id, crate::remote::hub::Wanted { services: vec![crate::remote::stream::Service::Control], shares: None }))
            .collect()
    }

    fn ready(&self, device: &str, _: &crate::remote::stream::Service) -> Result<crate::remote::hub::Serve, &'static str> {
        let (service, device) = (self.0.clone(), device.to_owned());
        Ok(Box::new(move |stream| {
            if let Some(Ok(server)) = service.upgrade().as_ref().and_then(|service| service.running().ok()).map(|running| running.server.as_ref()) {
                server.serve_control(&device, stream);
            }
        }))
    }

    fn push(&self, _: &str, _: &Value) -> Result<(), &'static str> {
        Ok(())
    }

    fn record(&self, _: &str, event: &str, outcome: &str, _: &crate::remote::stream::Service) {
        println!("{}", json!({ "link": event, "outcome": outcome }));
    }
}

fn run(service: &Service, line: &Value) -> Result<Value, &'static str> {
    let text = |name: &str| line[name].as_str().unwrap_or_default();
    match text("do") {
        "pair" => {
            let port = line["port"].as_u64().and_then(|port| u16::try_from(port).ok());
            service.pair_device(text("user"), text("host"), port, text("code")).map(|device| json!(device.id))
        }
        "call" => service.forward_within(text("id"), &line["request"], Duration::from_secs(60)),
        "devices" => Ok(json!(service.remote_devices())),
        "forget" => service.forget_device(text("id")).map(|_| Value::Null),
        "open" => {
            let level = serde_json::from_value(line["level"].clone()).map_err(|_| "badRequest")?;
            service.open_pairing(level).map(|opened| json!({ "code": opened.code, "account": opened.account }))
        }
        "controllers" => Ok(json!(service.controllers())),
        // The line that a terminal here runs to open a shell there.
        "shell" => service.shell_command(text("id")).map(Value::from),
        // The viewer of the system opens on the screen of the device.
        "screen" => service.open_screen(text("id")).map(|()| Value::Null),
        "log" => service.log().map(|entries| json!(entries)),
        _ => Err("badRequest"),
    }
}

/// `HOME` is the folder of the device, and `LAZY_WORKER_BY_HAND` says it again, so the test never opens the real one.
/// `LAZY_WORKER_TEST_PROGRAM` is the built app program, and `LAZY_WORKER_TEST_HELPER` what the lines of paired devices
/// run: a script that sets `HOME` and starts that program. With `LAZY_WORKER_TEST_DIALS`, it is a device with no SSH
/// server, as Windows: it opens the link to the ones that control it.
#[test]
#[ignore = "waits for lines"]
fn a_device_by_hand() {
    let folder = PathBuf::from(std::env::var_os("LAZY_WORKER_BY_HAND").expect("LAZY_WORKER_BY_HAND"));
    let program = PathBuf::from(std::env::var_os("LAZY_WORKER_TEST_PROGRAM").expect("LAZY_WORKER_TEST_PROGRAM"));
    let helper = std::env::var_os("LAZY_WORKER_TEST_HELPER").map_or_else(|| program.clone(), PathBuf::from);
    assert_eq!(std::env::var_os("HOME").as_deref(), Some(folder.as_os_str()));
    *crate::remote::askpass::TEST_PROGRAM.lock().unwrap() = Some(program);
    let layout = Layout::open(&crate::platform::config_root().unwrap().join(crate::remote::app_socket::IDENTIFIER), &std::env::temp_dir()).unwrap();
    let own = Arc::new(std::sync::OnceLock::new());
    let processes = crate::platform::system().processes;
    let dials = std::env::var_os("LAZY_WORKER_TEST_DIALS").is_some();
    let service = Arc::new(Service(Service::open(&layout, Some(folder), Some(helper), Socketed(own.clone()), processes, dials)));
    let _ = own.set(Arc::downgrade(&service));
    let _links = service.running().ok().and_then(|running| running.device_streams.clone()).filter(|_| dials).map(|streams| {
        crate::remote::hub::Hub::start(SshOpener(streams), Held(Arc::downgrade(&service)), crate::remote::hub::LIMITS)
    });
    println!("ready {:?}", service.0.as_ref().map(|_| ()));
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let answer = serde_json::from_str(&line).map_err(|_| "badMessage").and_then(|line| run(&service, &line));
        println!("{}", match answer {
            Ok(value) => json!({ "ok": value }),
            Err(code) => json!({ "error": code }),
        });
    }
}
