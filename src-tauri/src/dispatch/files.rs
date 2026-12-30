//! Files: the grant at the device that shares, the explorer, and the transfer queue.

use super::*;

pub(super) async fn run(
    request: Request,
    origin: Origin,
    app: &AppHandle,
) -> Result<Value, &'static str> {
    let _ = (&origin, app);
    match request {
        Request::GetFileShare => {
            Ok(origin.peer().map_or_else(
                || serde_json::json!({ "on": false }),
                |peer| app.state::<crate::remote::service::Service>().files_share(peer),
            ))
        }
        request @ (Request::ListFiles { .. }
        | Request::StatFile { .. }
        | Request::ReadFileChunk { .. }
        | Request::BeginUpload { .. }
        | Request::WriteFileChunk { .. }
        | Request::FinishUpload { .. }
        | Request::CancelUpload { .. }
        | Request::MakeFolder { .. }
        | Request::DeleteEntry { .. }
        | Request::RenameEntry { .. }) => {
            // Only a paired device has files here. The grant is read again now, so a grant that ended
            // or lost its write mode a moment ago refuses this request too.
            let peer = origin.peer().ok_or("notPermitted")?.to_owned();
            let app = app.clone();
            return tauri::async_runtime::spawn_blocking(move || {
                app.state::<crate::remote::service::Service>()
                    .files_for(&peer)?
                    .run(request)
            })
            .await
            .map_err(crate::journal::because("workerUnavailable"))?;
        }
        Request::GrantFiles { id, scope, folders, mode, minutes } => {
            return tauri::async_runtime::spawn_blocking({
                let app = app.clone();
                move || {
                    let service = app.state::<crate::remote::service::Service>();
                    let view = service.grant_files(&id, scope, &folders, mode, minutes)?;
                    // macOS asks about Desktop, Documents, and the like on the first read, so the
                    // person at this device answers now instead of when the other device browses.
                    let privacy = service.files_privacy(&view);
                    let mut value = json(view)?;
                    value["privacy"] = json(privacy)?;
                    Ok(value)
                }
            })
            .await
            .map_err(crate::journal::because("workerUnavailable"))?;
        }
        Request::RevokeFiles { id } => {
            app
                .state::<crate::remote::service::Service>()
                .revoke_files(&id)
                .map(|()| Value::Null)
        }
        Request::PickFiles => {
            return json(
                tauri::async_runtime::spawn_blocking({
                    let app = app.clone();
                    move || crate::remote::pick::files(&app)
                })
                .await
                .map_err(crate::journal::because("workerUnavailable"))??,
            );
        }
        Request::PickFolder => {
            return json(
                tauri::async_runtime::spawn_blocking({
                    let app = app.clone();
                    move || crate::remote::pick::folder(&app)
                })
                .await
                .map_err(crate::journal::because("workerUnavailable"))??,
            );
        }
        Request::PickSaveFile { name } => {
            return json(
                tauri::async_runtime::spawn_blocking({
                    let app = app.clone();
                    move || crate::remote::pick::save(&app, &name)
                })
                .await
                .map_err(crate::journal::because("workerUnavailable"))??,
            );
        }
        Request::QueueUpload { id, root, path, files } => {
            app.state::<crate::remote::service::Service>()
                .device(&id)
                .ok_or("notPermitted")?;
            app
                .state::<crate::remote::transfers::Transfers>()
                .queue_uploads(&id, &root, &path, &files)
                .map(|()| Value::Null)
        }
        Request::QueueDownload { id, root, paths, destination } => {
            app.state::<crate::remote::service::Service>()
                .device(&id)
                .ok_or("notPermitted")?;
            app
                .state::<crate::remote::transfers::Transfers>()
                .queue_downloads(&id, &root, &paths, &destination)
                .map(|()| Value::Null)
        }
        Request::OpenRemoteFile { id, root, path } => {
            app.state::<crate::remote::service::Service>()
                .device(&id)
                .ok_or("notPermitted")?;
            let base = app.path().app_config_dir().map_err(crate::journal::because("remoteIo"))?;
            let folder = crate::remote::transfers::open_folder(&base)?;
            app
                .state::<crate::remote::transfers::Transfers>()
                .queue_open(&id, &root, &path, &folder)
                .map(|()| Value::Null)
        }
        Request::GetTransfers => {
            Ok(app.state::<crate::remote::transfers::Transfers>().list())
        }
        Request::StopTransfer { id } => {
            app.state::<crate::remote::transfers::Transfers>().stop(id);
            Ok(Value::Null)
        }
        Request::ClearTransfers => {
            app.state::<crate::remote::transfers::Transfers>().clear();
            Ok(Value::Null)
        }
        _ => Err("badRequest"),
    }
}
