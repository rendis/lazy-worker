//! Proxy clients: the apps that leave through the proxy, their saved routes, and the proxy's own settings.

use super::*;

pub(super) async fn run(
    request: Request,
    app: &AppHandle,
    controller: &Controller,
) -> Result<Value, &'static str> {
    let locked = |code: &'static str| controller.lock().map_err(move |_| code);
    match request {
        Request::GetProxyNetwork => json(
            tauri::async_runtime::spawn_blocking(proxy::network)
                .await
                .map_err(|_| "workerUnavailable")?,
        ),
        Request::GetProxyPeers => json(locked("workerUnavailable")?.proxy.peers()),
        Request::GetProxyLog => {
            let tools = locked("workerUnavailable")?;
            #[allow(unused_mut)]
            let mut log = tools.proxy.log();
            // The connections of desktop apps that leave through another device's Pass-through, while they run.
            #[cfg(unix)]
            {
                log.extend(tools.providers.connections());
                log.sort_by_key(|entry| std::cmp::Reverse(entry.time));
            }
            json(log)
        }
        Request::DetectProxyApps => {
            let mut installs = tauri::async_runtime::spawn_blocking(proxy::detect).await.map_err(|_| "workerUnavailable")?;
            // A desktop app that runs through the saved route of its card needs no restart: only the others do.
            let (settings, providers) = {
                let tools = locked("workerUnavailable")?;
                (tools.activity.preferences().proxy, tools.providers.clone())
            };
            let routed = |id: &str| settings.apps.iter().find(|entry| entry.id == id).is_some_and(|entry| providers.routed_through(id, &entry.route));
            installs.claude_app_routed = installs.claude_app_running && routed("claude-app");
            installs.codex_app_routed = installs.codex_app_running && routed("codex-app");
            json(installs)
        }
        Request::OpenProxyInstallPage { client } => open_install_page(app.state::<crate::platform::System>().web_page.as_ref(), &client),
        Request::SetProxyRole { role } => update(app, controller, |p| p.proxy.role = role),
        Request::SetProxyPort { port } => {
            #[cfg(unix)]
            if locked("saveFailed")?.activity.preferences().providers.iter().any(|server| server.port == port) {
                return Err("providerPortTaken");
            }
            update(app, controller, |p| p.proxy.port = port)
        }
        Request::SetRemotePower { allowed } => update(app, controller, |p| p.proxy.remote_power = allowed),
        Request::LaunchProxyApp { id } => {
            let settings = locked("proxyLaunchFailed")?.activity.preferences().proxy;
            #[cfg(unix)]
            match settings.apps.iter().find(|entry| entry.id == id).map(|entry| entry.route.clone()) {
                Some(proxy::Route::DevicePlan { device }) => {
                    return super::launch::pass_through_route(app, controller, &settings, &id, super::launch::Through::Device(device), super::launch::Mode::Open).await.map(|_| Value::Null)
                }
                Some(proxy::Route::HubPassThrough { hub, via }) => {
                    return super::launch::pass_through_route(app, controller, &settings, &id, super::launch::Through::Hub(hub, via), super::launch::Mode::Open).await.map(|_| Value::Null)
                }
                _ => {}
            }
            json(
                tauri::async_runtime::spawn_blocking(move || proxy::launch(&settings, &id))
                    .await
                    .map_err(|_| "proxyLaunchFailed")??,
            )
        }
        Request::GetLostLaunches => {
            #[cfg(unix)]
            return json(locked("workerUnavailable")?.providers.lost());
            #[cfg(not(unix))]
            json(Vec::<()>::new())
        }
        Request::GetLinkStreams => {
            #[cfg(unix)]
            return json(app.state::<crate::remote::service::Service>().link_streams());
            #[cfg(not(unix))]
            Err("unsupported")
        }
        Request::ReopenProxyApp { id } => {
            #[cfg(unix)]
            {
                let (settings, providers) = {
                    let tools = locked("proxyLaunchFailed")?;
                    (tools.activity.preferences().proxy, tools.providers.clone())
                };
                // Only a desktop app whose saved route leaves through another device: a route of this device needs no restart.
                let route = settings.apps.iter().find(|entry| entry.id == id).map(|entry| entry.route.clone());
                let through = match route.clone() {
                    Some(proxy::Route::DevicePlan { device }) => super::launch::Through::Device(device),
                    Some(proxy::Route::HubPassThrough { hub, via }) => super::launch::Through::Hub(hub, via),
                    _ => return Err("reopenNothing"),
                };
                let route = route.ok_or("reopenNothing")?;
                let client = id.clone();
                tauri::async_runtime::spawn_blocking(move || providers.quit_to_reopen(&client, &route, &proxy::SystemDesktop))
                    .await
                    .map_err(|_| "proxyLaunchFailed")??;
                return super::launch::pass_through_route(app, controller, &settings, &id, through, super::launch::Mode::Open).await.map(|_| Value::Null);
            }
            #[cfg(not(unix))]
            {
                let _ = id;
                Err("unsupported")
            }
        }
        Request::SaveProxyApps { apps } => update(app, controller, |p| p.proxy.apps = apps),
        _ => Err("badRequest"),
    }
}

/// Opens the install page of a built-in client, or refuses a name that is not one.
pub(super) fn open_install_page(page: &dyn crate::platform::WebPage, client: &str) -> Result<Value, &'static str> {
    let built_in = proxy::BuiltIn::of(client).ok_or("badRequest")?;
    page.open(built_in.install_page())?;
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_install_page_opens_only_for_a_built_in_client() {
        let page = crate::platform::fake::WebPage::default();
        assert!(open_install_page(&page, "claude-app").is_ok());
        assert_eq!(page.opened.all(), vec!["https://claude.ai/download".to_owned()]);
        for unknown in ["", "custom-1", "https://example.com", "claude-app ", "CLAUDE-APP"] {
            assert_eq!(open_install_page(&page, unknown), Err("badRequest"));
        }
        assert_eq!(page.opened.all().len(), 1);
        for built_in in proxy::BuiltIn::ALL {
            assert!(crate::platform::web_page::openable(built_in.install_page()));
        }
    }
}
