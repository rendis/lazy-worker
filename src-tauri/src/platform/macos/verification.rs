//! The macOS adapter of `UserVerification`: LocalAuthentication with `LAPolicyDeviceOwnerAuthentication`, which asks
//! for Touch ID and falls back to the account password.

use crate::platform::{Code, UserVerification, VERIFY_DENIED, VERIFY_UNAVAILABLE};
use block2::RcBlock;
use objc2::{
    msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, Bool},
};
use objc2_foundation::{NSError, NSString};
use std::sync::{mpsc, Arc};

pub fn adapter() -> Arc<dyn UserVerification> {
    Arc::new(Macos)
}

#[link(name = "LocalAuthentication", kind = "framework")]
extern "C" {}

/// `LAPolicyDeviceOwnerAuthentication`: biometrics or the account password.
const DEVICE_OWNER_AUTHENTICATION: isize = 2;
/// `LAPolicyDeviceOwnerAuthenticationWithBiometrics`: Touch ID only.
const BIOMETRICS: isize = 1;
/// `LAErrorPasscodeNotSet`.
const PASSCODE_NOT_SET: isize = -5;

struct Macos;

impl UserVerification for Macos {
    fn biometrics(&self) -> bool {
        let Some(class) = AnyClass::get(c"LAContext") else { return false };
        // SAFETY: `LAContext` answers `new`; `canEvaluatePolicy:error:` takes a policy and an optional error out-parameter.
        unsafe {
            let context: Retained<AnyObject> = msg_send![class, new];
            let can: Bool = msg_send![&*context, canEvaluatePolicy: BIOMETRICS, error: std::ptr::null_mut::<*mut NSError>()];
            can.as_bool()
        }
    }

    fn verify(&self, reason: &str) -> Result<(), Code> {
        let class = AnyClass::get(c"LAContext").ok_or(VERIFY_UNAVAILABLE)?;
        // SAFETY: `LAContext` answers `new`; the returned object is owned by `context`.
        let context: Retained<AnyObject> = unsafe { msg_send![class, new] };
        let reason = NSString::from_str(reason);
        let (sender, receiver) = mpsc::channel();
        let answer = RcBlock::new(move |success: Bool, error: *mut NSError| {
            let code = if success.as_bool() {
                None
            } else if error.is_null() {
                Some(VERIFY_DENIED)
            } else {
                // SAFETY: the error object lives for the call of this block.
                let code: isize = unsafe { msg_send![error, code] };
                Some(if code == PASSCODE_NOT_SET { VERIFY_UNAVAILABLE } else { VERIFY_DENIED })
            };
            let _ = sender.send(code);
        });
        // SAFETY: the selector and its argument types are those of `-[LAContext evaluatePolicy:localizedReason:reply:]`.
        unsafe {
            let _: () = msg_send![&*context, evaluatePolicy: DEVICE_OWNER_AUTHENTICATION, localizedReason: &*reason, reply: &*answer];
        }
        match receiver.recv() {
            Ok(None) => Ok(()),
            Ok(Some(code)) => Err(code),
            Err(_) => Err(VERIFY_DENIED),
        }
    }
}
