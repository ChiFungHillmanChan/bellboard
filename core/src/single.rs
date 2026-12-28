//! One Bellboard at a time. When it is opened again, the one that is already there comes back.
//!
//! On Windows that is one for each user. Elsewhere it is one for each data folder. A Mac sees to it by itself only for one
//! and the same copy of the app. Two copies would both start every schedule, and each would write over what the other has
//! put into the files there.

#[cfg(unix)]
use std::fs::{self, File, TryLockError};
#[cfg(unix)]
use std::io::{self, Read, Write};
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
#[cfg(unix)]
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
#[cfg(unix)]
use std::path::Path;
#[cfg(unix)]
use std::time::{Duration, Instant};

/// For the one before to be gone: after an update the new version starts while the old one still ends.
#[cfg(unix)]
const ENDS: Duration = Duration::from_secs(5);

/// `true` for the first one in this folder. `again` runs each time another one was opened after it. When the lock cannot be
/// made, or anything else goes wrong, it is the first one: only another program that really has the lock keeps it from
/// starting.
#[cfg(unix)]
pub fn first(folder: &Path, again: impl Fn() + Send + 'static) -> bool {
    match hold(folder, again, ENDS) {
        Ok(Some(lock)) => {
            std::mem::forget(lock); // the system lets go of it once this program has ended, in whatever way
            true
        }
        Ok(None) => false,
        Err(_) => true,
    }
}

/// The lock, or nothing when another one has it for all this time. That one hears that this one was opened.
#[cfg(unix)]
fn hold(folder: &Path, again: impl Fn() + Send + 'static, longest: Duration) -> io::Result<Option<File>> {
    fs::create_dir_all(folder)?;
    // Rust opens each file so that it is closed in every program that this one starts. So none of those keeps the lock when
    // this app has ended.
    let lock = File::options().create(true).truncate(false).write(true).open(folder.join("open.lock"))?;
    let pipe = folder.join("open.again");
    let (began, mut told) = (Instant::now(), false);
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(TryLockError::Error(error)) => return Err(error),
            Err(TryLockError::WouldBlock) => {}
        }
        told = told || ring(&pipe).is_ok();
        if began.elapsed() >= longest {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    // Without it a second one ends all the same, and only does not bring this one back.
    let _ = listen(&pipe, again);
    Ok(Some(lock))
}

/// Tells the one that listens at this pipe. It is an error when nobody does, and nothing waits here.
#[cfg(unix)]
fn ring(pipe: &Path) -> io::Result<()> {
    only_a_pipe(File::options().write(true).custom_flags(libc::O_NONBLOCK).open(pipe)?)?.write_all(b"\n")
}

#[cfg(unix)]
fn listen(pipe: &Path, again: impl Fn() + Send + 'static) -> io::Result<()> {
    let name = std::ffi::CString::new(pipe.as_os_str().as_bytes())?;
    // SAFETY: a name that ends in 0. That of an earlier start is still there, and is as good.
    unsafe { libc::mkfifo(name.as_ptr(), 0o600) };
    // It is open for writing here too. Otherwise it would come to its end each time a second one has closed it.
    let mut pipe = only_a_pipe(File::options().read(true).write(true).open(pipe)?)?;
    std::thread::spawn(move || {
        let mut rung = [0; 64];
        loop {
            match pipe.read(&mut rung) {
                Ok(0) => break,
                Ok(_) => again(),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
    });
    Ok(())
}

/// Something else can be there under this name.
#[cfg(unix)]
fn only_a_pipe(file: File) -> io::Result<File> {
    if file.metadata()?.file_type().is_fifo() { Ok(file) } else { Err(io::ErrorKind::InvalidInput.into()) }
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};
    use std::sync::mpsc::channel;

    /// Whoever does not get the lock gives up sooner than in the app.
    const SOON: Duration = Duration::from_millis(300);

    #[test]
    fn the_second_one_in_a_folder_calls_the_first() {
        let dir = tempfile::tempdir().unwrap();
        let here = dir.path().join("data");
        let (send, called) = channel();
        let hears = move || {
            let _ = send.send(());
        };
        let one = hold(&here, hears, SOON);
        assert!(matches!(one, Ok(Some(_))), "it makes the folder, too");
        for _ in 0..2 {
            assert!(matches!(hold(&here, || panic!("this one does not stay"), SOON), Ok(None)));
            called.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        assert!(called.try_recv().is_err(), "once for each");
        assert!(matches!(hold(&dir.path().join("other"), || {}, SOON), Ok(Some(_))), "another folder is free");
    }

    /// However it has ended, and also while a program that it has started goes on. The holder is a program of its own.
    #[test]
    fn the_place_is_free_again_when_its_holder_is_gone() {
        const HERE: &str = "BELLBOARD_TEST_HOLDS";
        if let Some(folder) = std::env::var_os(HERE) {
            assert!(first(Path::new(&folder), || {}));
            let mut started = Command::new("/bin/sleep").arg("60").spawn().unwrap();
            fs::write(Path::new(&folder).join("draft"), started.id().to_string()).unwrap();
            fs::rename(Path::new(&folder).join("draft"), Path::new(&folder).join("started")).unwrap();
            started.wait().unwrap();
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let itself = std::env::current_exe().unwrap();
        let mut holder = Command::new(itself).args(["--exact", "single::tests::the_place_is_free_again_when_its_holder_is_gone"]).env(HERE, dir.path()).stdout(Stdio::null()).spawn().unwrap();
        let began = Instant::now();
        let started = loop {
            match fs::read_to_string(dir.path().join("started")) {
                Ok(pid) => break pid.parse::<i32>().unwrap(),
                Err(_) => assert!(began.elapsed() < Duration::from_secs(20), "the other program has not begun"),
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let taken = hold(dir.path(), || {}, SOON);
        holder.kill().unwrap();
        holder.wait().unwrap();
        let free = hold(dir.path(), || {}, SOON);
        // SAFETY: plain calls. It has slept for less than its time, so the pid is still its own.
        let goes_on = unsafe { (libc::kill(started, 0), libc::kill(started, libc::SIGKILL)) };
        assert_eq!(goes_on, (0, 0), "what it has started goes on");
        assert!(matches!(taken, Ok(None)));
        assert!(matches!(free, Ok(Some(_))));
    }

    /// As after an update.
    #[test]
    fn one_that_waits_is_the_first_once_the_other_has_ended() {
        let dir = tempfile::tempdir().unwrap();
        let old = hold(dir.path(), || {}, SOON).unwrap();
        let ends = std::thread::spawn(move || {
            std::thread::sleep(SOON);
            drop(old);
        });
        assert!(matches!(hold(dir.path(), || {}, Duration::from_secs(20)), Ok(Some(_))));
        ends.join().unwrap();
    }

    #[test]
    fn whatever_else_goes_wrong_the_app_starts() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        fs::write(&file, "").unwrap();
        assert!(first(&file, || {}), "there can be no folder");
        fs::create_dir(dir.path().join("open.lock")).unwrap();
        assert!(first(dir.path(), || {}), "nor a lock");
        // Another file has the name of the pipe. Then nobody hears of the second one, and it ends all the same.
        let here = dir.path().join("data");
        fs::create_dir(&here).unwrap();
        fs::write(here.join("open.again"), "mine").unwrap();
        let one = hold(&here, || panic!("nobody has called"), SOON);
        assert!(matches!((one, hold(&here, || {}, SOON)), (Ok(Some(_)), Ok(None))));
        assert_eq!(fs::read_to_string(here.join("open.again")).unwrap(), "mine", "and it stays as it is");
    }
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
