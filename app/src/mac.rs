//! Two things that only macOS can do: asking before it ends the app, and its notifications.

use block2::{Block, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::{class, define_class, ffi, msg_send, sel, AnyThread};
use objc2_foundation::{NSBundle, NSObject, NSString};
use std::sync::OnceLock;

#[link(name = "UserNotifications", kind = "framework")]
extern "C" {}

type MayQuit = Box<dyn Fn() -> bool + Send + Sync>;
static MAY_QUIT: OnceLock<MayQuit> = OnceLock::new();

/// Asked when the Dock, a shutdown or anything else wants to end the app: 1 is yes, 0 is not now.
extern "C-unwind" fn should_terminate(_this: *mut AnyObject, _cmd: Sel, _app: *mut AnyObject) -> usize {
    usize::from(MAY_QUIT.get().is_none_or(|may| may()))
}

/// The window library has no question for this, so its delegate gets the missing method.
pub fn ask_before_quit(may: impl Fn() -> bool + Send + Sync + 'static) -> bool {
    let Some(delegate) = AnyClass::get(c"TaoAppDelegateParent") else { return false };
    let _ = MAY_QUIT.set(Box::new(may));
    // SAFETY: the function has the arguments and the result that the type string describes:
    // an unsigned long from an object, a selector and an object.
    unsafe {
        let method = std::mem::transmute::<extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize, Imp>(should_terminate);
        ffi::class_addMethod(delegate as *const AnyClass as *mut AnyClass, sel!(applicationShouldTerminate:), method, c"Q@:@".as_ptr()).as_bool()
    }
}

type OnClick = Box<dyn Fn(String) + Send + Sync>;
static ON_CLICK: OnceLock<OnClick> = OnceLock::new();

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and this one has no Drop.
    #[unsafe(super(NSObject))]
    #[name = "BellboardNotices"]
    struct Notices;

    impl Notices {
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn clicked(&self, _center: &AnyObject, response: &AnyObject, done: &Block<dyn Fn()>) {
            // SAFETY: these are the documented properties of a response.
            let id: Retained<NSString> = unsafe {
                let notification: Retained<AnyObject> = msg_send![response, notification];
                let request: Retained<AnyObject> = msg_send![&*notification, request];
                msg_send![&*request, identifier]
            };
            if let Some(run) = ON_CLICK.get() {
                run(id.to_string());
            }
            done.call(());
        }

        /// Without this macOS shows nothing while the app is in front, also when its window is not.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn present(&self, _center: &AnyObject, _notification: &AnyObject, done: &Block<dyn Fn(usize)>) {
            const SOUND_LIST_BANNER: usize = 1 << 1 | 1 << 3 | 1 << 4;
            done.call((SOUND_LIST_BANNER,));
        }
    }
);

/// Only a real app has one: a bare program, as in tests, would be ended for asking.
fn center() -> Option<Retained<AnyObject>> {
    NSBundle::mainBundle().bundleIdentifier()?;
    // SAFETY: the class is in the framework linked above.
    unsafe { msg_send![class!(UNUserNotificationCenter), currentNotificationCenter] }
}

pub fn listen(on_click: impl Fn(String) + Send + Sync + 'static) {
    let (Some(center), Ok(())) = (center(), ON_CLICK.set(Box::new(on_click)).map_err(drop)) else { return };
    // SAFETY: a plain object with the two optional methods of the delegate. The center does not
    // keep it, so it is never released.
    unsafe {
        let notices: Retained<Notices> = msg_send![Notices::alloc(), init];
        let _: () = msg_send![&*center, setDelegate: &*notices];
        std::mem::forget(notices);
    }
}

/// `id`: a later one with the same id takes its place. macOS asks the user once whether this app
/// may show them at all.
pub fn notify(id: &str, title: &str, text: &str) {
    let Some(center) = center() else { return };
    let (id, title, text) = (NSString::from_str(id), NSString::from_str(title), NSString::from_str(text));
    let to = center.clone();
    let send = RcBlock::new(move |allowed: Bool, _error: *mut AnyObject| {
        if !allowed.as_bool() {
            return;
        }
        // SAFETY: documented classes and properties, with arguments of the documented types.
        unsafe {
            let content: Retained<AnyObject> = msg_send![class!(UNMutableNotificationContent), new];
            let sound: Retained<AnyObject> = msg_send![class!(UNNotificationSound), defaultSound];
            let _: () = msg_send![&*content, setTitle: &*title];
            let _: () = msg_send![&*content, setBody: &*text];
            let _: () = msg_send![&*content, setSound: &*sound];
            let now: *const AnyObject = std::ptr::null();
            let request: Retained<AnyObject> = msg_send![class!(UNNotificationRequest), requestWithIdentifier: &*id, content: &*content, trigger: now];
            let done: *const Block<dyn Fn(*mut AnyObject)> = std::ptr::null();
            let _: () = msg_send![&*to, addNotificationRequest: &*request, withCompletionHandler: done];
        }
    });
    const SOUND_ALERT: usize = 1 << 1 | 1 << 2;
    // SAFETY: as above; the system copies the block.
    unsafe { msg_send![&*center, requestAuthorizationWithOptions: SOUND_ALERT, completionHandler: &*send] }
}

/// Takes back what is no longer true, such as a question that has been answered.
pub fn withdraw(id: &str) {
    let Some(center) = center() else { return };
    let ids = objc2_foundation::NSArray::from_retained_slice(&[NSString::from_str(id)]);
    // SAFETY: documented method, with a list of texts.
    unsafe { msg_send![&*center, removeDeliveredNotificationsWithIdentifiers: &*ids] }
}
