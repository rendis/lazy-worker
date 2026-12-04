//! The mailbox between devices. Its handlers live in `remote::mailbox`.

use super::*;

pub(super) async fn run(
    request: Request,
    origin: Origin,
    app: &AppHandle,
) -> Result<Value, &'static str> {
    let _ = (&origin, app);
    match request {
        request @ (Request::MailboxPut { .. }
        | Request::MailboxPutSecret { .. }
        | Request::MailboxPollSecrets
        | Request::MailboxCopySecret { .. }
        | Request::MailboxBegin { .. }
        | Request::MailboxWrite { .. }
        | Request::MailboxFinish { .. }
        | Request::MailboxAbort { .. }
        | Request::MailboxPoll
        | Request::MailboxRead { .. }
        | Request::MailboxAck { .. }
        | Request::MailboxList { .. }
        | Request::MailboxSummary
        | Request::MailboxCheck { .. }
        | Request::MailboxSendText { .. }
        | Request::MailboxSendPaths { .. }
        | Request::MailboxPaste { .. }
        | Request::MailboxCancel { .. }
        | Request::MailboxRetry { .. }
        | Request::MailboxRemove { .. }
        | Request::MailboxClear { .. }
        | Request::MailboxMarkRead { .. }
        | Request::MailboxReveal { .. }
        | Request::MailboxOpen { .. }
        | Request::MailboxSetFolder { .. }) => {
            #[cfg(unix)]
            {
                let app = app.clone();
                return tauri::async_runtime::spawn_blocking(move || crate::remote::mailbox::run(&app, origin, request))
                    .await
                    .map_err(|_| "workerUnavailable")?;
            }
            #[cfg(not(unix))]
            {
                let _ = request;
                Err("unsupported")
            }
        }
        _ => Err("badRequest"),
    }
}
