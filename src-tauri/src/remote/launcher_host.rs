//! Bridges Unix-only subsystems (remote devices, local actions, provider servers) into `crate::launcher`.

use crate::{
    actions::Actions,
    devices::Kind,
    launcher::{
        ActiveMirror, CachedApp, DeviceRemoteData, DeviceSummary, Host, LauncherAction,
        LauncherProvider,
    },
    remote::{client::REQUEST_TIMEOUT, service::Service},
    Controller,
};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

pub struct AppHost(pub AppHandle);

impl Host for AppHost {
    fn local_actions(&self) -> Vec<LauncherAction> {
        let Some(actions) = self.0.try_state::<Actions>() else {
            return Vec::new();
        };
        actions
            .list()
            .into_iter()
            .map(|view| LauncherAction {
                id: view.id,
                name: view.name,
                description: view.description,
            })
            .collect()
    }

    fn local_providers(&self) -> Vec<LauncherProvider> {
        let Some(controller) = self.0.try_state::<Controller>() else {
            return Vec::new();
        };
        let Ok(tools) = controller.lock() else {
            return Vec::new();
        };
        let servers = tools.activity.preferences().providers;
        let providers = tools.providers.clone();
        drop(tools);

        let statuses = providers.statuses(&servers);
        servers
            .iter()
            .zip(statuses)
            .map(|(server, status)| LauncherProvider {
                id: server.id.clone(),
                name: server.name.clone(),
                template: server.template.clone(),
                icon: server.icon.clone(),
                on: status.on,
                has_key: providers.has_key(&server.id).unwrap_or(false),
            })
            .collect()
    }

    fn devices(&self) -> Vec<DeviceSummary> {
        let Some(service) = self.0.try_state::<Service>() else {
            return Vec::new();
        };
        service
            .remote_devices()
            .into_iter()
            .map(|dev| DeviceSummary {
                id: dev.id,
                name: dev.name,
                kind: match dev.kind {
                    Kind::Laptop => "laptop".into(),
                    Kind::Desktop => "desktop".into(),
                },
                online: dev.online,
                refusal: dev.refusal,
                held: dev.held,
                pinned_apps: dev.apps.pinned,
            })
            .collect()
    }

    fn mirrors(&self) -> Vec<ActiveMirror> {
        let Some(service) = self.0.try_state::<Service>() else {
            return Vec::new();
        };
        service
            .app_mirrors()
            .into_iter()
            .map(|(device_id, bundle_id)| ActiveMirror {
                device_id,
                bundle_id,
            })
            .collect()
    }

    fn fetch_device(&self, id: &str) -> DeviceRemoteData {
        let Some(service) = self.0.try_state::<Service>() else {
            return DeviceRemoteData::default();
        };
        let mut data = DeviceRemoteData::default();

        let Ok(session) = service.forward_within(id, &json!({ "command": "getSession" }), REQUEST_TIMEOUT) else {
            return data;
        };
        data.reachable = true;
        if let Some(caps) = session
            .pointer("/permissions/capabilities")
            .and_then(Value::as_array)
        {
            data.capabilities = caps
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
        } else {
            // Backward compatibility with older peers that only send boolean flags.
            if session.pointer("/permissions/control").and_then(Value::as_bool) == Some(true) {
                data.capabilities.push("tools".into());
            }
            if session.pointer("/permissions/applications").and_then(Value::as_bool) == Some(true) {
                data.capabilities.push("applications".into());
            }
            if session.pointer("/permissions/actions").and_then(Value::as_bool) == Some(true) {
                data.capabilities.push("actions".into());
            }
            if session.pointer("/permissions/screen").and_then(Value::as_bool) == Some(true) {
                data.capabilities.push("screen".into());
            }
        }
        data.shell_active = session.get("shell").is_some_and(|v| !v.is_null());

        let has = |cap: &str| data.capabilities.iter().any(|c| c == cap);

        if has("applications") || has("useApplications") {
            if let Ok(Value::Array(list)) = service.forward_within(
                id,
                &json!({ "command": "listApplications" }),
                REQUEST_TIMEOUT,
            ) {
                data.apps = list
                    .into_iter()
                    .filter_map(|item| {
                        let bundle_id = item.get("bundleId")?.as_str()?.to_owned();
                        let name = item.get("name")?.as_str()?.to_owned();
                        let version = item
                            .get("version")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        let open = item.get("open").and_then(Value::as_bool).unwrap_or(false);
                        let badge = item
                            .get("badge")
                            .and_then(Value::as_str)
                            .map(str::to_owned);
                        let terminal = item
                            .get("terminal")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        let route_through = item
                            .pointer("/route/through")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned);
                        let routed = item
                            .pointer("/route/routed")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        let icon_path = service.cached_icon_local(id, &bundle_id, &version);
                        Some(CachedApp {
                            bundle_id,
                            name,
                            version,
                            open,
                            badge,
                            terminal,
                            route_through,
                            routed,
                            icon_path,
                        })
                    })
                    .collect();
            }
        }

        if has("actions") {
            if let Ok(Value::Array(list)) = service.forward_within(
                id,
                &json!({ "command": "listActions" }),
                REQUEST_TIMEOUT,
            ) {
                data.actions = list
                    .into_iter()
                    .filter_map(|item| {
                        Some(LauncherAction {
                            id: item.get("id")?.as_str()?.to_owned(),
                            name: item.get("name")?.as_str()?.to_owned(),
                            description: item
                                .get("description")
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                        })
                    })
                    .collect();
            }
        }

        if let Ok(shared) = service.forward_within(
            id,
            &json!({ "command": "getSharedProviders" }),
            REQUEST_TIMEOUT,
        ) {
            data.pass_through_on = shared.get("passThrough").and_then(Value::as_bool);
            data.remote_power = shared
                .get("remotePower")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            if let Some(servers) = shared.get("servers").and_then(Value::as_array) {
                data.providers = servers
                    .iter()
                    .filter_map(|srv| {
                        Some(LauncherProvider {
                            id: srv.get("id")?.as_str()?.to_owned(),
                            name: srv.get("name")?.as_str()?.to_owned(),
                            template: srv
                                .get("template")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_owned(),
                            icon: srv
                                .get("icon")
                                .and_then(Value::as_str)
                                .unwrap_or("server")
                                .to_owned(),
                            on: srv.get("on").and_then(Value::as_bool).unwrap_or(false),
                            has_key: srv.get("hasKey").and_then(Value::as_bool).unwrap_or(false),
                        })
                    })
                    .collect();
            }
        }

        data
    }
}
