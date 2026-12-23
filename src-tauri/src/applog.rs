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

/// Writes the copy for a bug report next to the log, see report.rs.
pub fn report() -> Result<PathBuf, String> {
    let log = LOG.get().ok_or("There is no log")?.lock().unwrap_or_else(|e| e.into_inner());
    log.report(&crate::report::own_names())
}

struct Log {
    dir: PathBuf,
}

impl Log {
    /// 0 is the current file, then the older ones.
    fn file(&self, n: u32) -> PathBuf {
        self.dir.join(if n == 0 { format!("{NAME}.log") } else { format!("{NAME}.{n}.log") })
    }

    /// The previous file and the current one, cleaned.
    fn report(&self, names: &[String]) -> Result<PathBuf, String> {
        let mut text = String::new();
        for n in [1, 0] {
            match std::fs::read(self.file(n)) {
                Ok(b) => text += &String::from_utf8_lossy(&b),
                Err(e) if n == 1 && e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("Cannot read the log: {e}")),
            }
        }
        let to = self.dir.join(format!("{NAME}-report.log"));
        std::fs::write(&to, crate::report::make(&text, names, MAX as usize)).map_err(|e| format!("Cannot save the copy of the log: {e}"))?;
        Ok(to)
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

#[cfg(unix)]
fn now() -> String {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis();
    let secs = (ms / 1000) as libc::time_t;
    // SAFETY: both pointers are to live locals; `t` is only read after it was filled in.
    let t = unsafe {
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&secs, &mut t);
        t
    };
    format!(
        "{}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        t.tm_year + 1900, t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec, ms % 1000
    )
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
        let (n, digits) = (now(), |s: &str| s.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect::<String>());
        assert_eq!(digits(&n), "0000-00-00 00:00:00.000", "{n}");
    }

    #[test]
    fn report_is_a_clean_copy() {
        let t = TempDir::new();
        let l = Log { dir: t.path().join("logs") };
        assert!(l.report(&[]).unwrap_err().starts_with("Cannot read the log"));
        let (old, new) = ("T  connected to http://192.168.1.5:8080\r\n", "T  library in C:\\Users\\Ann\\Games\r\n");
        t.put("logs/retro-library.log", new);
        l.report(&[]).unwrap();
        assert_eq!(t.read("logs/retro-library-report.log"), b"T  library in C:\\Users\\<user>\\Games\r\n");
        t.put("logs/retro-library.1.log", old);
        assert_eq!(l.report(&[]).unwrap(), t.path().join("logs").join("retro-library-report.log"));
        assert_eq!(
            String::from_utf8(t.read("logs/retro-library-report.log")).unwrap(),
            "T  connected to http://<address>:8080\r\nT  library in C:\\Users\\<user>\\Games\r\n"
        );
        assert_eq!((t.read("logs/retro-library.1.log"), t.read("logs/retro-library.log")), (old.into(), new.into()));
        t.put("logs/retro-library.1.log", "x\r\n".repeat(MAX as usize / 2));
        l.report(&[]).unwrap();
        let r = t.read("logs/retro-library-report.log");
        assert!(r.len() <= MAX as usize && r.ends_with(b"Games\r\n"));
    }
}
