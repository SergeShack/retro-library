//! The Windows Recycle Bin. Files that it would not take are left alone, never deleted for good.

/// Tests must not fill the Recycle Bin of whoever runs them.
#[cfg(test)]
pub fn recycle(files: &[std::path::PathBuf]) -> Result<(), String> {
    files.iter().try_for_each(std::fs::remove_file).map_err(|e| e.to_string())
}

#[cfg(all(not(windows), not(test)))]
pub fn recycle(_files: &[std::path::PathBuf]) -> Result<(), String> {
    Err("the Recycle Bin is only supported on Windows".into())
}

#[cfg(all(windows, not(test)))]
pub use win::recycle;

#[cfg(all(windows, not(test)))]
mod win {
    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    /// SHFILEOPSTRUCTW as 64-bit Windows lays it out.
    #[repr(C)]
    struct FileOp {
        hwnd: *mut c_void,
        func: u32,
        from: *const u16,
        to: *const u16,
        flags: u16,
        aborted: i32,
        mappings: *mut c_void,
        title: *const u16,
    }
    const FO_DELETE: u32 = 3;
    /// Silent, no confirmation, undo possible, no error windows; and should Windows still want to
    /// delete something for good, it has to ask.
    const FLAGS: u16 = 0x0004 | 0x0010 | 0x0040 | 0x0400 | 0x4000;
    const HKCU: isize = 0x8000_0001_u32 as i32 as isize;
    const RRF_RT_REG_DWORD: u32 = 0x10;
    const DRIVE_FIXED: u32 = 3;

    #[link(name = "shell32")]
    extern "system" {
        fn SHFileOperationW(op: *mut FileOp) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
        fn GetVolumePathNameW(path: *const u16, root: *mut u16, len: u32) -> i32;
        fn GetVolumeNameForVolumeMountPointW(root: *const u16, name: *mut u16, len: u32) -> i32;
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(key: isize, sub: *const u16, value: *const u16, flags: u32, kind: *mut u32, data: *mut u32, size: *mut u32) -> i32;
    }

    fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
        s.as_ref().encode_wide().chain([0]).collect()
    }

    /// A setting of the Recycle Bin on one volume.
    fn setting(volume: &str, name: &str) -> Option<u32> {
        let key = wide(format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{volume}"));
        let (name, mut v, mut size) = (wide(name), 0, 4);
        // SAFETY: both strings end with a zero; `v` has the 4 bytes that `size` promises.
        let r = unsafe { RegGetValueW(HKCU, key.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), &mut v, &mut size) };
        (r == 0).then_some(v)
    }

    /// Windows deletes for good what does not fit, and where there is no bin.
    fn check(dir: &Path, total: u64) -> Result<(), String> {
        let (path, mut root, mut guid) = (wide(dir), [0u16; 261], [0u16; 64]);
        // SAFETY: the buffers are as long as said, and the strings end with a zero.
        let fixed = unsafe {
            GetVolumePathNameW(path.as_ptr(), root.as_mut_ptr(), 261) != 0
                && GetDriveTypeW(root.as_ptr()) == DRIVE_FIXED
                && GetVolumeNameForVolumeMountPointW(root.as_ptr(), guid.as_mut_ptr(), 64) != 0
        };
        if !fixed {
            return Err("this drive has no Recycle Bin".into());
        }
        let name = String::from_utf16_lossy(&guid);
        let volume = name.find('{').zip(name.find('}')).map(|(a, b)| &name[a..=b]).unwrap_or_default();
        if setting(volume, "NukeOnDelete") == Some(1) {
            return Err("the Recycle Bin is turned off for this drive".into());
        }
        match setting(volume, "MaxCapacity") {
            Some(mb) if total > (mb as u64) << 20 => Err(format!("they do not fit in the Recycle Bin of this drive ({mb} MB)")),
            _ => Ok(()),
        }
    }

    /// Moves files of one folder to the Recycle Bin in one step.
    pub fn recycle(files: &[PathBuf]) -> Result<(), String> {
        let dir = files.first().and_then(|f| f.parent()).ok_or("nothing to delete")?;
        let total = files.iter().map(|f| f.metadata().map(|m| m.len())).sum::<Result<u64, _>>().map_err(|e| e.to_string())?;
        check(dir, total)?;
        let mut from = Vec::new();
        for f in files {
            let w = wide(std::path::absolute(f).map_err(|e| e.to_string())?);
            if w.len() > 260 {
                return Err(format!("the path is too long for the Recycle Bin: {}", f.display()));
            }
            from.extend(w);
        }
        from.push(0);
        let mut op = FileOp {
            hwnd: std::ptr::null_mut(),
            func: FO_DELETE,
            from: from.as_ptr(),
            to: std::ptr::null(),
            flags: FLAGS,
            aborted: 0,
            mappings: std::ptr::null_mut(),
            title: std::ptr::null(),
        };
        // SAFETY: `from` is a list of zero-ended strings with one more zero at the end, and outlives the call.
        let r = unsafe { SHFileOperationW(&mut op) };
        if r != 0 || op.aborted != 0 {
            return Err(format!("Windows did not move them to the Recycle Bin (code {r})"));
        }
        Ok(())
    }
}
