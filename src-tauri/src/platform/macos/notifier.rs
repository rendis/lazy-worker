//! The macOS adapter of `Notifier`, through `UNUserNotificationCenter`.
//!
//! Tauri's notification plugin does not tell a desktop app which notification was clicked, so the app owns the delegate.
//! Each banner carries its route.

use crate::platform::{Answer, Button, Notice, Notifier, OnAnswer, Permission, Sound};
use block2::RcBlock;
use objc2::{
    define_class, msg_send, rc::Retained, runtime::ProtocolObject, AllocAnyThread, DefinedClass,
    MainThreadMarker,
};
use objc2_app_kit::NSSound;
use objc2_foundation::{NSArray, NSDictionary, NSObject, NSObjectProtocol, NSSet, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent, UNNotification,
    UNNotificationAction, UNNotificationActionOptions, UNNotificationCategory, UNNotificationCategoryOptions,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationSettings, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};
use std::{ptr::NonNull, sync::{mpsc, Arc}, time::Duration};

const ROUTE_KEY: &str = "route";
/// The category of a banner with buttons. Only the question of a detected meeting has them.
const BUTTONS_CATEGORY: &str = "lazyworker.meeting.prompt";
/// The identifiers of macOS for a click on the banner itself and for its close button start so.
const SYSTEM_ACTIONS: &str = "com.apple.UNNotification";

pub fn adapter() -> Arc<dyn Notifier> {
    Arc::new(Center)
}

struct Center;

struct Ivars {
    on_answer: OnAnswer,
}

define_class!(
    // SAFETY: NSObject has no subclassing rules, and the delegate keeps only a closure.
    #[unsafe(super(NSObject))]
    #[name = "LazyWorkerNotificationDelegate"]
    #[ivars = Ivars]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        // A banner that arrives while the app is in front still shows. The app plays its own sound.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            completion: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            completion.call((UNNotificationPresentationOptions::Banner
                | UNNotificationPresentationOptions::List,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            completion: &block2::DynBlock<dyn Fn()>,
        ) {
            let request = response.notification().request();
            let route = request
                .content()
                .userInfo()
                .objectForKey(&NSString::from_str(ROUTE_KEY))
                .and_then(|value| value.downcast::<NSString>().ok())
                .map_or_else(|| "bell".to_owned(), |value| value.to_string());
            let action = response.actionIdentifier().to_string();
            let button = (!action.starts_with(SYSTEM_ACTIONS)).then_some(action);
            (self.ivars().on_answer)(Answer { id: request.identifier().to_string(), route, button });
            completion.call(());
        }
    }
);

fn center() -> Retained<UNUserNotificationCenter> {
    UNUserNotificationCenter::currentNotificationCenter()
}

fn ask(answered: impl Fn() + 'static) {
    let answer = RcBlock::new(move |_granted: objc2::runtime::Bool, _error: *mut objc2_foundation::NSError| answered());
    center().requestAuthorizationWithOptions_completionHandler(
        UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
        &answer,
    );
}

/// The category names the buttons in the language of the app, so it is set again each time.
fn set_buttons(buttons: &[Button]) {
    let actions: Vec<_> = buttons
        .iter()
        .map(|button| {
            UNNotificationAction::actionWithIdentifier_title_options(
                &NSString::from_str(button.id),
                &NSString::from_str(button.label),
                UNNotificationActionOptions::empty(),
            )
        })
        .collect();
    let category = UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
        &NSString::from_str(BUTTONS_CATEGORY),
        &NSArray::from_retained_slice(&actions),
        &NSArray::new(),
        UNNotificationCategoryOptions::empty(),
    );
    center().setNotificationCategories(&NSSet::from_retained_slice(&[category]));
}

impl Notifier for Center {
    fn install(&self, on_answer: OnAnswer) {
        if MainThreadMarker::new().is_none() {
            return;
        }
        let delegate: Retained<Delegate> = {
            let this = Delegate::alloc().set_ivars(Ivars { on_answer });
            // SAFETY: NSObject's init takes no arguments.
            unsafe { msg_send![super(this), init] }
        };
        center().setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        // The center keeps a weak reference, so the delegate lives as long as the app.
        std::mem::forget(delegate);
        // A refusal only leaves the banners off. The bell and the sound still work.
        ask(|| {});
    }

    /// It waits at most two seconds for the answer.
    fn permission(&self) -> Permission {
        let (sender, receiver) = mpsc::channel();
        let answer = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
            // SAFETY: The center passes valid settings for the length of the call.
            let status = unsafe { settings.as_ref() }.authorizationStatus();
            let _ = sender.send(match status {
                UNAuthorizationStatus::NotDetermined => Permission::Undecided,
                UNAuthorizationStatus::Denied => Permission::Denied,
                _ => Permission::Allowed,
            });
        });
        center().getNotificationSettingsWithCompletionHandler(&answer);
        receiver.recv_timeout(Duration::from_secs(2)).unwrap_or(Permission::Unknown)
    }

    fn request(&self, answered: Box<dyn Fn() + Send>) {
        ask(answered);
    }

    fn post(&self, notice: &Notice) {
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(notice.title));
        content.setBody(&NSString::from_str(notice.body));
        let key = NSString::from_str(ROUTE_KEY);
        let value = NSString::from_str(notice.route);
        let info: Retained<NSDictionary<NSString, NSString>> =
            NSDictionary::from_slices(&[&*key], &[&*value]);
        // SAFETY: The dictionary holds only strings, which a notification can store, and erasing its
        // key and value types keeps the same object.
        unsafe { content.setUserInfo(&Retained::cast_unchecked::<NSDictionary>(info)) };
        if !notice.buttons.is_empty() {
            set_buttons(notice.buttons);
            content.setCategoryIdentifier(&NSString::from_str(BUTTONS_CATEGORY));
        }
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(notice.id),
            &content,
            None,
        );
        center().addNotificationRequest_withCompletionHandler(&request, None);
    }

    fn withdraw(&self, id: &str) {
        let ids = NSArray::from_retained_slice(&[NSString::from_str(id)]);
        let center = center();
        center.removeDeliveredNotificationsWithIdentifiers(&ids);
        center.removePendingNotificationRequestsWithIdentifiers(&ids);
    }

    fn play(&self, sound: Sound) {
        let name = match sound {
            Sound::Tink => "Tink",
            Sound::Pop => "Pop",
            Sound::Glass => "Glass",
        };
        if let Some(sound) = NSSound::soundNamed(&NSString::from_str(name)) {
            sound.play();
        }
    }
}
