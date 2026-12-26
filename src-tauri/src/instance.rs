//! Where the library lives, and one running app per library: two would write the same database.

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};

/// Points the app at another data folder. Tests must set it to a temporary one.
pub const DATA_DIR_VAR: &str = "RETROLIBRARY_DATA_DIR";

/// `var` is the value of RETROLIBRARY_DATA_DIR and wins without any fallback. Otherwise the data
/// is next to the exe (portable), or in `app_data` when that folder is not writable or not given.
pub fn data_dir(var: Option<PathBuf>, exe_dir: Option<&Path>, app_data: impl FnOnce() -> PathBuf) -> Result<PathBuf, String> {
    if let Some(dir) = var.filter(|d| !d.as_os_str().is_empty()) {
        if !dir.is_absolute() {
            return Err(format!("{DATA_DIR_VAR} must be a full path: {}", dir.display()));
        }
        return writable(&dir).then(|| dir.clone()).ok_or_else(|| format!("{DATA_DIR_VAR}: cannot write to {}", dir.display()));
    }
    if let Some(dir) = exe_dir.map(|d| d.join("RetroLibraryData")) {
        if writable(&dir) {
            return Ok(dir);
        }
    }
    let dir = app_data();
    let _ = std::fs::create_dir_all(&dir);
    Ok(dir)
}

fn writable(dir: &Path) -> bool {
    let probe = dir.join(".write-test");
    let ok = std::fs::create_dir_all(dir).is_ok() && std::fs::write(&probe, b"ok").is_ok();
    let _ = std::fs::remove_file(probe);
    ok
}

/// Holds the library for as long as it lives; the system lets go when the process ends, even in a crash.
pub struct Claim(#[allow(dead_code)] Option<File>);

/// Err with the other process's id when an app already has this library open.
pub fn claim(dir: &Path) -> Result<Claim, u32> {
    let pid_file = dir.join(".running-pid");
    // Where locks don't work (some network drives) the app still has to start.
    let Ok(lock) = File::create(dir.join(".running")) else { return Ok(Claim(None)) };
    match lock.try_lock() {
        Ok(()) => {
            let _ = std::fs::write(pid_file, std::process::id().to_string());
            Ok(Claim(Some(lock)))
        }
        Err(TryLockError::WouldBlock) => {
            Err(std::fs::read_to_string(pid_file).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0))
        }
        Err(TryLockError::Error(_)) => Ok(Claim(None)),
    }
}

/// The same for a new version that the old one started: waits until that one has closed.
pub fn claim_after(dir: &Path, wait: std::time::Duration) -> Result<Claim, u32> {
    let end = std::time::Instant::now() + wait;
    loop {
        match claim(dir) {
            Err(_) if std::time::Instant::now() < end => std::thread::sleep(std::time::Duration::from_millis(100)),
            done => return done,
        }
    }
}

/// Brings the other app's window to the front. One that is still starting shows itself.
#[cfg(windows)]
pub fn show_window_of(pid: u32) {
    use std::ffi::c_void;
    type Hwnd = *mut c_void;

    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(cb: extern "system" fn(Hwnd, isize) -> i32, param: isize) -> i32;
        fn GetWindowThreadProcessId(hwnd: Hwnd, pid: *mut u32) -> u32;
        fn GetClassNameW(hwnd: Hwnd, name: *mut u16, len: i32) -> i32;
        fn IsWindowVisible(hwnd: Hwnd) -> i32;
        fn IsIconic(hwnd: Hwnd) -> i32;
        fn ShowWindow(hwnd: Hwnd, cmd: i32) -> i32;
        fn SetForegroundWindow(hwnd: Hwnd) -> i32;
    }
    const SW_RESTORE: i32 = 9;

    extern "system" fn each(hwnd: Hwnd, pid: isize) -> i32 {
        let (mut owner, mut class) = (0u32, [0u16; 32]);
        // SAFETY: plain calls with pointers to live locals; a stale handle just fails.
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut owner);
            let n = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32).max(0) as usize;
            if owner as isize != pid || String::from_utf16_lossy(&class[..n]) != "Tauri Window" || IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            SetForegroundWindow(hwnd);
        }
        0
    }
    // SAFETY: `each` matches the callback type and keeps nothing.
    unsafe { EnumWindows(each, pid as isize) };
}

#[cfg(not(windows))]
pub fn show_window_of(_pid: u32) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;

    #[test]
    fn one_app_per_library() {
        let (a, b) = (TempDir::new(), TempDir::new());
        let first = claim(a.path()).ok().expect("free library");
        assert_eq!(claim(a.path()).err(), Some(std::process::id()));
        assert!(claim(b.path()).is_ok(), "another library can be open at the same time");
        let dir = a.path().to_path_buf();
        let next = std::thread::spawn(move || claim_after(&dir, std::time::Duration::from_secs(10)).is_ok());
        std::thread::sleep(std::time::Duration::from_millis(200));
        drop(first);
        assert!(next.join().unwrap(), "an update waits for the old version");
        assert!(claim(a.path()).is_ok(), "free again once the app is closed");
    }

    #[test]
    fn data_folder_choice() {
        let t = TempDir::new();
        let (exe, custom, app_data) = (t.path().join("exe"), t.path().join("custom"), t.path().join("appdata"));
        let pick = |var: Option<PathBuf>, exe: &Path| data_dir(var, Some(exe), || app_data.clone());
        assert_eq!(pick(None, &exe).unwrap(), exe.join("RetroLibraryData"));
        assert_eq!(pick(Some("".into()), &exe).unwrap(), exe.join("RetroLibraryData"));
        let other = t.path().join("exe2");
        assert_eq!(pick(Some(custom.clone()), &other).unwrap(), custom);
        assert!(!other.exists(), "the folder next to the exe is not even created");
        // A bad value must never fall back to the real library.
        assert!(pick(Some("relative".into()), &other).is_err());
        std::fs::write(t.path().join("file"), b"").unwrap();
        assert!(pick(Some(t.path().join("file").join("x")), &other).is_err());
        assert!(!other.exists());
        assert_eq!(pick(None, &t.path().join("file")).unwrap(), app_data);
        assert_eq!(data_dir(None, None, || app_data.clone()).unwrap(), app_data);
    }
}
