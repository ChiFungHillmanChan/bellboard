//! One Bellboard at a time. When it is opened again while its window is closed, the one that is
//! already there comes back. On a Mac the system does this by itself.

/// `true` for the first one. `again` runs each time another one was opened after it.
#[cfg(not(windows))]
pub fn first(_name: &str, _again: impl Fn() + Send + 'static) -> bool {
    true
}

#[cfg(windows)]
pub fn first(name: &str, again: impl Fn() + Send + 'static) -> bool {
    use std::ptr::null;
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject, INFINITE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
    let name: Vec<u16> = format!("Local\\{name}").encode_utf16().chain([0]).collect();
    // SAFETY: a name that ends in 0. The event is kept until the program ends.
    unsafe {
        let event = CreateEventW(null(), 0, 0, name.as_ptr());
        if event.is_null() {
            return true;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // The user has just opened this one, so it may hand on the right to be in front.
            AllowSetForegroundWindow(ASFW_ANY);
            SetEvent(event);
            return false;
        }
        let event = event as usize;
        std::thread::spawn(move || {
            while WaitForSingleObject(event as _, INFINITE) == 0 {
                again();
            }
        });
    }
    true
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn the_second_one_calls_the_first() {
        let (send, called) = std::sync::mpsc::channel();
        let name = format!("bellboard-test-{}", std::process::id());
        assert!(first(&name, move || {
            let _ = send.send(());
        }));
        for _ in 0..2 {
            assert!(!first(&name, || panic!("this one does not stay")));
            called.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        }
    }
}
