//! What the app did and what went wrong, in logs/retro-library.log of the data folder.
//! PINs and session cookies never go in here.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const NAME: &str = "retro-library";
const MAX: u64 = 1 << 20;

static LOG: OnceLock<Mutex<Log>> = OnceLock::new();

/// Writes a line, as format!() does. Does nothing before init(), so tests log nowhere.
macro_rules! log {
    ($($t:tt)*) => { $crate::applog::write(&format!($($t)*)) };
}
pub(crate) use log;

pub fn init(data_dir: &Path) {
    let _ = LOG.set(Mutex::new(Log { dir: data_dir.join("logs") }));
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        log!("CRASH {p}");
        before(p);
    }));
}

pub fn write(line: &str) {
    if let Some(l) = LOG.get() {
        l.lock().unwrap_or_else(|e| e.into_inner()).write(&now(), line);
    }
}

pub fn path() -> Option<PathBuf> {
    Some(LOG.get()?.lock().ok()?.file(0))
}

struct Log {
    dir: PathBuf,
}

impl Log {
    /// 0 is the current file, then the older ones.
    fn file(&self, n: u32) -> PathBuf {
        self.dir.join(if n == 0 { format!("{NAME}.log") } else { format!("{NAME}.{n}.log") })
    }

    /// A log that cannot be written must not get in the way of anything.
    fn write(&self, time: &str, line: &str) {
        let _ = std::fs::create_dir_all(&self.dir);
        if std::fs::metadata(self.file(0)).is_ok_and(|m| m.len() > MAX) {
            let _ = std::fs::rename(self.file(1), self.file(2));
            let _ = std::fs::rename(self.file(0), self.file(1));
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(self.file(0)) {
            let _ = f.write_all(format!("{time}  {}\r\n", line.trim().replace("\r\n", " | ").replace('\n', " | ")).as_bytes());
        }
    }
}

/// Local time, the one on the owner's clock.
#[cfg(windows)]
fn now() -> String {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(t: *mut [u16; 8]);
    }
    let mut t = [0u16; 8];
    // SAFETY: SYSTEMTIME is eight 16-bit numbers.
    unsafe { GetLocalTime(&mut t) };
    let [y, mo, _, d, h, mi, s, ms] = t;
    format!("{y}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}.{ms:03}")
}

#[cfg(not(windows))]
fn now() -> String {
    crate::db::now().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;

    #[test]
    fn keeps_three_files() {
        let t = TempDir::new();
        let l = Log { dir: t.path().join("logs") };
        l.write("T", "one\ntwo\r\nthree\n");
        assert_eq!(t.read("logs/retro-library.log"), b"T  one | two | three\r\n");
        for n in 1..=4 {
            t.put("logs/retro-library.log", format!("{n}").repeat(MAX as usize + 1));
            l.write("T", "next");
        }
        assert_eq!(t.files(), ["logs/retro-library.1.log", "logs/retro-library.2.log", "logs/retro-library.log"]);
        assert_eq!(t.read("logs/retro-library.log"), b"T  next\r\n");
        assert!(t.read("logs/retro-library.1.log").starts_with(b"4") && t.read("logs/retro-library.2.log").starts_with(b"3"));
        assert!(now().len() > 5);
    }
}
