//! The desktop app of an AI client (Claude App, Codex App) that another device opens here opens as Open of Open my
//! apps does: by the route that the person here saved for it. A device names only the application, by its bundle id
//! from the scanned list; the route is the one saved here, and the launch goes through the same request as Open.

use crate::apps::{AppRoute, ByRoute};
use crate::dispatch::{self, Origin, Request};
use crate::proxy::{self, ProxySettings, Route};
use crate::providers::Desktop;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// The pass-through that the route leaves by is off, or this device may not use it now.
pub const APP_ROUTE_OFF: &str = "appRouteOff";
/// The app could not open by its route for another reason.
pub const APP_ROUTE_FAILED: &str = "appRouteFailed";
/// How long an app opened by its route has to show its process before the window is looked for.
const START_WAIT: Duration = Duration::from_secs(10);
const START_POLL: Duration = Duration::from_millis(100);

/// The client of the desktop app `bundle` and its saved route, when that route does not leave straight from here.
pub fn client_of(settings: &ProxySettings, bundle: &str) -> Option<(String, Route)> {
    let built_in = proxy::BuiltIn::ALL.into_iter().find(|built_in| built_in.is_app() && built_in.bundle() == Some(bundle))?;
    let saved = settings.apps.iter().find(|app| app.id == built_in.id())?;
    (saved.route != Route::Plan).then(|| (saved.id.clone(), saved.route.clone()))
}

/// What a refusal of Open says to the device that asked: its words name the device of the route there.
fn refusal(code: &'static str) -> &'static str {
    match code {
        "passThroughOffOn" | "hubNotShared" | "passThroughNeedsControl" => APP_ROUTE_OFF,
        _ => APP_ROUTE_FAILED,
    }
}

/// The routes of this app, for the applications list and for openings from other devices.
pub struct Routes(pub AppHandle);

impl Routes {
    fn settings(&self) -> Option<ProxySettings> {
        let controller = self.0.try_state::<crate::Controller>()?;
        let tools = controller.lock().ok()?;
        Some(tools.activity.preferences().proxy)
    }

    /// The name of the device that the route leaves through, as this device knows it.
    fn through(&self, route: &Route) -> String {
        let Some(service) = self.0.try_state::<super::service::Service>() else { return String::new() };
        match route {
            Route::DevicePlan { device } => service.device(device).map(|device| device.name),
            Route::HubPassThrough { hub, via: None } => service.peer_name(hub),
            Route::HubPassThrough { hub, via: Some(via) } => service.hub_share(hub).and_then(|share| share.bridged_from(via).map(|bridged| bridged.name.clone())),
            _ => None,
        }
        .unwrap_or_default()
    }
}

impl ByRoute for Routes {
    fn note(&self, bundle: &str) -> Option<AppRoute> {
        let (client, route) = client_of(&self.settings()?, bundle)?;
        let routed = self.0.try_state::<crate::Controller>().and_then(|controller| controller.lock().ok().map(|tools| tools.providers.routed(&client))).unwrap_or(false);
        Some(AppRoute { through: self.through(&route), routed })
    }

    fn open(&self, bundle: &str) -> Result<bool, &'static str> {
        let Some((client, _)) = self.settings().and_then(|settings| client_of(&settings, bundle)) else { return Ok(false) };
        let desktop = proxy::SystemDesktop;
        // One that runs is shown as it is: the route reaches only an app that opens.
        if desktop.pid(bundle).is_some() {
            return Ok(false);
        }
        // The same request as Open. It waits on a thread of its own, which no runtime has entered, whoever calls.
        let request = Request::LaunchProxyApp { id: client };
        let launched = std::thread::scope(|scope| {
            scope.spawn(|| tauri::async_runtime::block_on(dispatch::handle(&self.0, Origin::Local, request))).join()
        })
        .map_err(|_| APP_ROUTE_FAILED)?;
        match launched {
            Ok(_) => {}
            // It opened in between: it is shown as it is.
            Err("passThroughAppRunning") => return Ok(false),
            Err(code) => return Err(refusal(code)),
        }
        let deadline = Instant::now() + START_WAIT;
        while desktop.pid(bundle).is_none() {
            if Instant::now() >= deadline {
                return Err(APP_ROUTE_FAILED);
            }
            std::thread::sleep(START_POLL);
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(route: Route) -> ProxySettings {
        let mut settings = ProxySettings::default();
        settings.apps.iter_mut().filter(|app| app.id == "claude-app").for_each(|app| app.route = route.clone());
        settings
    }

    #[test]
    fn only_a_desktop_app_with_a_route_that_leaves_elsewhere_opens_by_it() {
        let claude = proxy::desktop_bundle("claude-app").unwrap();
        let through = Route::HubPassThrough { hub: "a".repeat(32), via: None };
        assert_eq!(client_of(&settings(through.clone()), claude), Some(("claude-app".into(), through)));
        // The plan from here opens as any application does.
        assert_eq!(client_of(&settings(Route::Plan), claude), None);
        // Another application, and the command-line clients, have no desktop app.
        let device = Route::DevicePlan { device: "b".repeat(32) };
        assert_eq!(client_of(&settings(device.clone()), "com.apple.TextEdit"), None);
        assert_eq!(client_of(&settings(device), ""), None);
    }

    #[test]
    fn a_refusal_names_only_what_the_other_device_can_say() {
        for off in ["passThroughOffOn", "hubNotShared", "passThroughNeedsControl"] {
            assert_eq!(refusal(off), APP_ROUTE_OFF);
        }
        for other in ["proxyLaunchFailed", "remoteFailed", "hubChannelUnavailable", "<b>x</b>"] {
            assert_eq!(refusal(other), APP_ROUTE_FAILED);
        }
    }
}
