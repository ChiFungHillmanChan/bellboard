//! What only macOS can do: asking before it ends the app, its notifications, and saying which files were copied.

use block2::{Block, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::{class, define_class, ffi, msg_send, sel, AnyThread};
use objc2_foundation::{NSBundle, NSObject, NSString};
use std::path::PathBuf;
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

/// The files and folders on the pasteboard, as after "Copy" in the Finder. Only where they are: the pasteboard holds no
/// more of them, and nothing of them is opened here.
pub fn copied_paths() -> Vec<PathBuf> {
    let Some(pasteboard) = AnyClass::get(c"NSPasteboard") else { return Vec::new() };
    // SAFETY: documented method of the class, which answers with the pasteboard of the system or with nothing.
    let board: Option<Retained<AnyObject>> = unsafe { msg_send![pasteboard, generalPasteboard] };
    board.map_or_else(Vec::new, |board| paths_on(&board))
}

/// The files and folders on this pasteboard.
fn paths_on(board: &AnyObject) -> Vec<PathBuf> {
    let kind = NSString::from_str("public.file-url");
    let mut paths = Vec::new();
    // SAFETY: documented methods of NSPasteboard, NSArray, NSPasteboardItem and NSURL, with arguments and results of
    // the documented types. Each of them can answer with nothing.
    unsafe {
        let items: Option<Retained<AnyObject>> = msg_send![board, pasteboardItems];
        let Some(items) = items else { return paths };
        let count: usize = msg_send![&*items, count];
        for i in 0..count {
            let item: Option<Retained<AnyObject>> = msg_send![&*items, objectAtIndex: i];
            let Some(item) = item else { continue };
            let address: Option<Retained<NSString>> = msg_send![&*item, stringForType: &*kind];
            let Some(address) = address else { continue };
            let url: Option<Retained<AnyObject>> = msg_send![class!(NSURL), URLWithString: &*address];
            let Some(url) = url else { continue };
            // Also for an address that names a file by its number on the disk: this is where it is now.
            let path: Option<Retained<NSString>> = msg_send![&*url, path];
            paths.extend(path.map(|path| PathBuf::from(path.to_string())));
        }
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// On a pasteboard of the test's own: what the user has copied is neither read nor replaced. A name with a space
    /// and with letters that an address writes in another way has to come back as it is on the disk.
    #[test]
    fn files_on_a_pasteboard_are_told_by_where_they_are_and_words_are_no_file() {
        let folder = std::env::temp_dir().join(format!("bellboard-pasteboard-{}", std::process::id()));
        let file = folder.join("two words/筆記.txt");
        fs::create_dir_all(folder.join("two words")).unwrap();
        fs::write(&file, "x").unwrap();
        let real = |paths: &[PathBuf]| paths.iter().map(|path| fs::canonicalize(path).unwrap()).collect::<Vec<_>>();
        // SAFETY: documented methods of NSPasteboard and NSURL, with arguments and results of the documented types.
        unsafe {
            let board: Option<Retained<AnyObject>> = msg_send![class!(NSPasteboard), pasteboardWithUniqueName];
            let board = board.expect("a pasteboard of its own");
            let _: isize = msg_send![&*board, clearContents];
            let urls = [&file, &folder].map(|path| -> Retained<AnyObject> { msg_send![class!(NSURL), fileURLWithPath: &*NSString::from_str(path.to_str().unwrap())] });
            let wrote: bool = msg_send![&*board, writeObjects: &*objc2_foundation::NSArray::from_retained_slice(&urls)];
            // A computer that builds without anybody signed in may have no pasteboard. There is nothing to prove on it.
            if wrote {
                assert_eq!(real(&paths_on(&board)), real(&[file, folder.clone()]));
                let _: isize = msg_send![&*board, clearContents];
                let wrote: bool = msg_send![&*board, setString: &*NSString::from_str("/tmp/words"), forType: &*NSString::from_str("public.utf8-plain-text")];
                assert!(wrote);
                assert_eq!(paths_on(&board), Vec::<PathBuf>::new());
            } else {
                eprintln!("no pasteboard on this computer: nothing was tried");
            }
            let _: () = msg_send![&*board, releaseGlobally];
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
