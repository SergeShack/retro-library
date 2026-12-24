//! Disc images with a file per track, made into one .bin with one .cue ("Game_mixed.cue"): some
//! emulators read nothing else. The tracks are put one after another as they are, and every INDEX
//! moves by the length of the tracks before it.
//!
//! A CloneCD image (.ccd) becomes the same: its .img is copied, and ccd.rs writes the sheet.
//!
//! Multibin2bin, a popular tool for the same job, writes wrong marks: past 60 minutes it loses the
//! hour (62:29:02 becomes 02:29:02), and it ignores the frames of a track's own pregap. Such .cue
//! files are recognized and can be corrected; the .bin next to them is fine.

use crate::scan::referenced;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const SECTOR: u64 = 2352;
const HOUR: u64 = 60 * 60 * 75;
/// How a data sector begins; audio never does.
pub const SYNC: [u8; 12] = [0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0];
const SUFFIX: &str = "_mixed";
/// Where the separate tracks go if they are not to stay. The scan passes by folders with a dot.
pub const ORIGINALS: &str = ".original";

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Job {
    Join,
    /// Only the marks in an existing _mixed.cue are wrong.
    Fix,
    /// A good one-file image that still has its separate tracks or its wrong .cue.
    Tracks,
}

/// The .cue with a file per track, and those files; or the .ccd with its .img.
#[derive(Debug)]
pub struct Originals {
    cue: PathBuf,
    parts: Vec<(PathBuf, u64)>,
    /// The .sub of a CloneCD image. Nothing of it is in the new file but the marks of the pauses.
    sub: Option<PathBuf>,
    pub bytes: u64,
}

impl Originals {
    /// The .cue comes last: while it is there, the tracks can still be found.
    fn paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.parts.iter().map(|(p, _)| p).chain(&self.sub).chain([&self.cue])
    }
}

#[derive(Debug)]
pub struct Plan {
    pub job: Job,
    pub out_cue: PathBuf,
    out_bin: PathBuf,
    text: String,
    /// None if the separate tracks are gone.
    pub originals: Option<Originals>,
    /// "Game_mixed.cue.old", the sheet from before a correction. A correction makes one.
    wrong_sheet: Option<PathBuf>,
    /// Size of the new file.
    pub bytes: u64,
    pub tracks: usize,
}

impl Plan {
    /// What can be deleted once the image is good: how many files, and the size of the tracks.
    pub fn old_files(&self) -> (usize, u64) {
        let (n, bytes) = self.originals.as_ref().map_or((0, 0), |o| (o.paths().count(), o.bytes));
        (n + self.wrong_sheet.is_some() as usize, bytes)
    }
}

#[derive(Debug, PartialEq)]
pub enum Skip {
    /// One file already, with good marks.
    Already,
    Cannot(String),
}

fn cannot<T>(why: impl Into<String>) -> Result<T, Skip> {
    Err(Skip::Cannot(why.into()))
}

fn read(cue: &Path) -> Result<String, Skip> {
    let b = std::fs::read(cue).map_err(|e| Skip::Cannot(e.to_string()))?;
    Ok(String::from_utf8_lossy(&b).trim_start_matches('\u{feff}').to_string())
}

fn frames(msf: &str) -> Option<u64> {
    let mut n = msf.split(':').map(|x| x.parse::<u64>().ok());
    let (m, s, f) = (n.next()??, n.next()??, n.next()??);
    (n.next().is_none() && s < 60 && f < 75).then_some((m * 60 + s) * 75 + f)
}

fn msf(n: u64) -> String {
    format!("{:02}:{:02}:{:02}", n / 4500, n / 75 % 60, n % 75)
}

/// The words of a line, the first in upper case.
fn words(line: &str) -> (String, Vec<&str>) {
    let w: Vec<&str> = line.split_whitespace().collect();
    (w.first().map(|x| x.to_uppercase()).unwrap_or_default(), w)
}

/// Every INDEX of a sheet, in frames.
fn marks(text: &str) -> Option<Vec<u64>> {
    text.lines().map(words).filter(|(k, _)| k == "INDEX").map(|(_, w)| frames(w.get(2)?)).collect()
}

/// Gives back the hours that marks lost. A track starts after the one before it, and an audio track
/// does not start on a data sector. A pregap is never an hour long.
fn restore_hours(text: &str, is_data: &mut dyn FnMut(u64) -> bool) -> Option<String> {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let mut starts = Vec::new();
    let (mut audio, mut last) = (false, 0);
    for (k, w) in lines.iter().map(|l| words(l)) {
        if k == "TRACK" {
            audio = w.get(2)?.eq_ignore_ascii_case("AUDIO");
        } else if k == "INDEX" && *w.get(1)? == "01" {
            let written = frames(w.get(2)?)?;
            let mut at = written;
            while at < last || (audio && is_data(at)) {
                at += HOUR;
            }
            starts.push(at);
            last = at;
        }
    }
    let (mut out, mut track) = (String::new(), 0);
    for l in lines {
        match words(l) {
            (k, w) if k == "INDEX" => {
                let start = *starts.get(usize::checked_sub(track, 1)?)?;
                let (no, mut at) = (*w.get(1)?, frames(w.get(2)?)?);
                match no {
                    "01" => at = start,
                    "00" => at += start.saturating_sub(at) / HOUR * HOUR,
                    _ => while at < start { at += HOUR },
                }
                out += &format!("    INDEX {no} {}", msf(at));
            }
            (k, _) => {
                track += (k == "TRACK") as usize;
                out += l.trim_end();
            }
        }
        out += "\r\n";
    }
    Some(out)
}

struct Sheet {
    text: String,
    parts: Vec<(PathBuf, u64)>,
    sub: Option<PathBuf>,
    bytes: u64,
}

impl Sheet {
    fn originals(self, cue: &Path) -> (String, Option<Originals>) {
        (self.text, Some(Originals { cue: cue.into(), parts: self.parts, sub: self.sub, bytes: self.bytes }))
    }
}

fn has_ext(p: &Path, ext: &str) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

/// Whether there is something to convert.
fn is_separate(image: &Path) -> bool {
    if has_ext(image, "ccd") { image.is_file() } else { referenced(image).len() > 1 }
}

fn ccd_sheet(ccd: &Path, bin_name: &str) -> Result<Sheet, Skip> {
    let mut files = referenced(ccd).into_iter();
    let name = files.next().unwrap_or_default();
    let (img, sub) = (ccd.with_file_name(&name), files.next().map(|f| ccd.with_file_name(f)));
    let bytes = match std::fs::metadata(&img) {
        Ok(m) if m.is_file() => m.len(),
        _ => return cannot(format!("{name} is missing")),
    };
    if bytes == 0 || bytes % SECTOR != 0 {
        return cannot(format!("{name} is damaged: its size is not a whole number of sectors"));
    }
    let text = crate::ccd::sheet(&read(ccd)?, &img, sub.as_deref(), bin_name, msf).map_err(Skip::Cannot)?;
    Ok(Sheet { text, parts: vec![(img, bytes)], sub, bytes })
}

/// The one-file version of a .cue.
fn join_sheet(cue: &Path, bin_name: &str) -> Result<Sheet, Skip> {
    if has_ext(cue, "ccd") {
        return ccd_sheet(cue, bin_name);
    }
    let dir = cue.parent().unwrap_or(Path::new(""));
    let mut names = referenced(cue).into_iter();
    let (mut text, mut parts) = (String::new(), Vec::<(PathBuf, u64)>::new());
    let (mut before, mut size) = (0, 0);
    for l in read(cue)?.lines().filter(|l| !l.trim().is_empty()) {
        match words(l) {
            (k, w) if k == "FILE" => {
                if !w.last().is_some_and(|t| t.eq_ignore_ascii_case("BINARY")) {
                    return cannot("its tracks are not raw .bin files");
                }
                let Some(name) = names.next() else { return cannot("its .cue cannot be read") };
                let path = dir.join(&name);
                before += size;
                size = match std::fs::metadata(&path) {
                    Ok(m) if m.is_file() => m.len(),
                    _ => return cannot(format!("{name} is missing")),
                };
                if size == 0 || size % SECTOR != 0 {
                    return cannot(format!("{name} is damaged: its size is not a whole number of sectors"));
                }
                if parts.is_empty() {
                    text += &format!("FILE \"{bin_name}\" BINARY\r\n");
                }
                parts.push((path, size));
            }
            (k, w) if k == "TRACK" => {
                let kind = w.get(2).map(|t| t.to_uppercase()).unwrap_or_default();
                if kind != "AUDIO" && !kind.ends_with("/2352") {
                    return cannot(format!("tracks of type {kind} cannot be joined"));
                }
                text += &format!("{}\r\n", l.trim_end());
            }
            (k, w) if k == "INDEX" => {
                let at = w.get(2).and_then(|t| frames(t)).filter(|at| at * SECTOR <= size);
                let (Some(no), Some(at)) = (w.get(1), at) else { return cannot(format!("its .cue has a wrong line: {}", l.trim())) };
                text += &format!("    INDEX {no} {}\r\n", msf(before / SECTOR + at));
            }
            _ => text += &format!("{}\r\n", l.trim_end()),
        }
    }
    Ok(Sheet { text, parts, sub: None, bytes: before + size })
}

/// What to do with a game's image.
pub fn plan(image: &Path) -> Result<Plan, Skip> {
    let is_cue = has_ext(image, "cue");
    let is_disc = is_cue || has_ext(image, "ccd");
    let (Some(dir), Some(stem), true) = (image.parent(), image.file_stem().map(|s| s.to_string_lossy().to_string()), is_disc) else {
        return cannot("only .cue and .ccd images can be converted");
    };
    if let Some(base) = stem.strip_suffix(SUFFIX).filter(|_| is_cue) {
        let places = [dir.to_path_buf(), dir.join(ORIGINALS)];
        let source = ["cue", "ccd"].iter().flat_map(|e| places.iter().map(move |d| d.join(format!("{base}.{e}")))).find(|p| is_separate(p));
        return fix(image, source.as_deref());
    }
    let (out_cue, bin_name) = (dir.join(format!("{stem}{SUFFIX}.cue")), format!("{stem}{SUFFIX}.bin"));
    if !is_separate(image) {
        return Err(Skip::Already);
    }
    if out_cue.exists() {
        return fix(&out_cue, Some(image));
    }
    let out_bin = dir.join(&bin_name);
    if out_bin.exists() {
        return cannot(format!("{bin_name} is already there, but without its .cue"));
    }
    let s = join_sheet(image, &bin_name)?;
    let bytes = s.bytes;
    let (text, originals) = s.originals(image);
    let tracks = track_count(&text);
    Ok(Plan { job: Job::Join, out_cue, out_bin, text, originals, wrong_sheet: None, bytes, tracks })
}

fn track_count(text: &str) -> usize {
    text.lines().filter(|l| words(l).0 == "TRACK").count()
}

/// Checks the marks of an existing one-file .cue: against the separate tracks if they are still
/// there, otherwise only for lost hours.
fn fix(mixed: &Path, source: Option<&Path>) -> Result<Plan, Skip> {
    let files = referenced(mixed);
    let [bin] = &files[..] else { return cannot("its _mixed.cue does not describe a single file") };
    let out_bin = mixed.parent().unwrap_or(Path::new("")).join(bin);
    let Ok(size) = std::fs::metadata(&out_bin).map(|m| m.len()) else { return cannot(format!("{bin} is missing")) };
    let old = read(mixed)?;
    let Some(old_marks) = marks(&old) else { return cannot("its _mixed.cue cannot be read") };
    let sheet = source.and_then(|cue| Some((cue, join_sheet(cue, bin).ok()?))).filter(|(_, s)| s.bytes == size);
    let (from_tracks, originals) = match sheet {
        Some((cue, s)) => {
            let (text, originals) = s.originals(cue);
            (Some(text), originals)
        }
        None => (None, None),
    };
    let text = from_tracks.or_else(|| {
        let mut f = std::fs::File::open(&out_bin).ok()?;
        restore_hours(&old, &mut |at| {
            let mut head = [0; 12];
            f.seek(SeekFrom::Start(at * SECTOR)).and_then(|_| f.read_exact(&mut head)).is_ok() && head == SYNC
        })
    });
    let Some(text) = text else { return cannot("its _mixed.cue cannot be read") };
    let new = marks(&text).unwrap_or_default();
    let kinds = |t: &str| t.lines().filter(|l| words(l).0 == "TRACK").map(|l| l.trim().to_string()).collect::<Vec<_>>();
    let good = new == old_marks && kinds(&text) == kinds(&old);
    let wrong_sheet = Some(with_ext(mixed, "old")).filter(|f| !good || f.is_file());
    if good && originals.is_none() && wrong_sheet.is_none() {
        return Err(Skip::Already);
    }
    if new.iter().any(|at| at * SECTOR > size) {
        return cannot("the marks in its _mixed.cue are wrong, and the separate tracks are needed to correct them");
    }
    let tracks = track_count(&text);
    let job = if good { Job::Tracks } else { Job::Fix };
    Ok(Plan { job, out_cue: mixed.into(), out_bin, text, originals, wrong_sheet, bytes: 0, tracks })
}

/// Does it. `progress` gets the bytes written so far and says whether to go on; false = stopped.
/// Nothing is left behind after an error or a stop, and no existing file is changed, except that
/// a corrected .cue replaces the wrong one, which is kept as "Game_mixed.cue.old".
pub fn run(p: &Plan, progress: &mut dyn FnMut(u64) -> bool) -> Result<bool, String> {
    let write_cue = || {
        let tmp = with_ext(&p.out_cue, "part");
        std::fs::write(&tmp, &p.text).and_then(|_| std::fs::rename(&tmp, &p.out_cue)).map_err(|e| e.to_string())
    };
    if p.job == Job::Tracks {
        return Ok(true);
    }
    if p.job == Job::Fix {
        let old = with_ext(&p.out_cue, "old");
        if !old.exists() {
            std::fs::copy(&p.out_cue, &old).map_err(|e| e.to_string())?;
        }
        return write_cue().map(|_| true);
    }
    let dir = p.out_bin.parent().unwrap_or(Path::new(""));
    if let Some(free) = free_space(dir).filter(|f| *f < p.bytes + (64 << 20)) {
        return Err(format!("not enough space on the disk: {} MB needed, {} MB free", p.bytes >> 20, free >> 20));
    }
    let tmp = with_ext(&p.out_bin, "part");
    let parts = p.originals.as_ref().map_or(&[][..], |o| &o.parts);
    let copied = copy(parts, &tmp, progress);
    if !matches!(copied, Ok(true)) {
        let _ = std::fs::remove_file(&tmp);
        return copied.map_err(|e| e.to_string());
    }
    std::fs::rename(&tmp, &p.out_bin).map_err(|e| e.to_string())?;
    write_cue().inspect_err(|_| {
        let _ = std::fs::remove_file(&p.out_bin);
    })?;
    Ok(true)
}

fn with_ext(p: &Path, more: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(".");
    s.push(more);
    s.into()
}

fn copy(parts: &[(PathBuf, u64)], to: &Path, progress: &mut dyn FnMut(u64) -> bool) -> std::io::Result<bool> {
    let mut out = std::fs::File::create(to)?;
    let mut buf = vec![0; 4 << 20];
    let mut done = 0;
    for (path, size) in parts {
        let mut f = std::fs::File::open(path)?;
        let start = done;
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            done += n as u64;
            if !progress(done) {
                return Ok(false);
            }
        }
        if done - start != *size {
            return Err(std::io::Error::other(format!("{} changed while it was read", path.display())));
        }
    }
    out.sync_all()?;
    Ok(true)
}

/// Whether nothing but this image needs its separate tracks, and they all lie in one folder.
fn only_ours(p: &Plan, o: &Originals) -> Result<(), String> {
    let stay = |why: String| Err(format!("the separate tracks stay where they are: {why}"));
    let dir = o.cue.parent().unwrap_or(Path::new(""));
    let name = |f: &Path| f.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if o.paths().any(|f| f.parent() != Some(dir) || *f == p.out_bin || *f == p.out_cue) {
        return stay("they are in different folders".into());
    }
    let ours: Vec<String> = o.paths().map(|f| name(f)).collect();
    // A playlist may also be one folder up.
    for (d, playlists) in [(Some(dir), false), (dir.parent(), true)] {
        for e in d.and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten() {
            let other = e.path();
            if other == o.cue || (playlists && !name(&other).ends_with(".m3u")) {
                continue;
            }
            if referenced(&other).iter().any(|r| ours.contains(&name(Path::new(&r.replace('\\', "/"))))) {
                return stay(format!("{} uses them too", e.file_name().to_string_lossy()));
            }
        }
    }
    Ok(())
}

/// Moves the separate tracks and their .cue into a subfolder, unless another image uses them.
pub fn put_originals_away(p: &Plan) -> Result<(), String> {
    let Some(o) = &p.originals else { return Ok(()) };
    let dir = o.cue.parent().unwrap_or(Path::new(""));
    if dir.file_name().is_some_and(|n| n == ORIGINALS) {
        return Ok(());
    }
    only_ours(p, o)?;
    let to = dir.join(ORIGINALS);
    std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
    if let Some(there) = o.paths().map(|f| to.join(f.file_name().unwrap_or_default())).find(|f| f.exists()) {
        return Err(format!("{} is already there", there.display()));
    }
    for f in o.paths() {
        std::fs::rename(f, to.join(f.file_name().unwrap_or_default())).map_err(|e| format!("{}: {e}", f.display()))?;
    }
    Ok(())
}

/// Hands the separate tracks, their .cue and the wrong sheet to `recycle`, but only if the joined
/// image is good, and after comparing every byte of the tracks with it. false = stopped, nothing deleted.
pub fn delete_old_files(
    p: &Plan,
    recycle: &dyn Fn(&[PathBuf]) -> Result<(), String>,
    progress: &mut dyn FnMut(u64) -> bool,
) -> Result<bool, String> {
    if let Some(o) = &p.originals {
        only_ours(p, o)?;
    }
    let now = read(&p.out_cue).ok().and_then(|t| marks(&t));
    let bin = referenced(&p.out_cue).first().map(|b| p.out_cue.with_file_name(b));
    if now.is_none() || now != marks(&p.text) || bin.as_ref() != Some(&p.out_bin) {
        return Err("the old files stay: the new .cue is not as it should be".into());
    }
    match p.originals.as_ref().map_or(Ok(Some(true)), |o| same(&o.parts, &p.out_bin, progress)) {
        Ok(Some(true)) => {}
        Ok(Some(false)) => return Err("the separate tracks stay: the joined file differs from them".into()),
        Ok(None) => return Ok(false),
        Err(e) => return Err(format!("the separate tracks stay, they could not be compared: {e}")),
    }
    let files: Vec<PathBuf> = p.originals.iter().flat_map(|o| o.paths()).chain(&p.wrong_sheet).cloned().collect();
    if files.is_empty() {
        return Ok(true);
    }
    recycle(&files).map_err(|e| format!("the old files were not deleted: {e}"))?;
    if let Some(left) = files.iter().find(|f| f.exists()) {
        return Err(format!("not everything was deleted: {} is still there", left.display()));
    }
    if let Some(dir) = p.originals.as_ref().and_then(|o| o.cue.parent()).filter(|d| d.file_name().is_some_and(|n| n == ORIGINALS)) {
        let _ = std::fs::remove_dir(dir); // only goes if empty
    }
    Ok(true)
}

/// Whether the file is exactly the parts one after another; None = stopped.
fn same(parts: &[(PathBuf, u64)], joined: &Path, progress: &mut dyn FnMut(u64) -> bool) -> std::io::Result<Option<bool>> {
    let mut all = std::fs::File::open(joined)?;
    let (mut a, mut b) = (vec![0; 4 << 20], vec![0; 4 << 20]);
    let mut done = 0;
    for (path, size) in parts {
        let mut f = std::fs::File::open(path)?;
        if f.metadata()?.len() != *size {
            return Ok(Some(false));
        }
        let mut left = *size;
        while left > 0 {
            let n = left.min(a.len() as u64) as usize;
            f.read_exact(&mut a[..n])?;
            if all.read_exact(&mut b[..n]).is_err() || a[..n] != b[..n] {
                return Ok(Some(false));
            }
            left -= n as u64;
            done += n as u64;
            if !progress(done) {
                return Ok(None);
            }
        }
    }
    Ok(Some(all.read(&mut b)? == 0))
}

#[cfg(windows)]
fn free_space(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(dir: *const u16, free: *mut u64, total: *mut u64, all_free: *mut u64) -> i32;
    }
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0;
    // SAFETY: `wide` ends with a zero, `free` outlives the call, the other two may be null.
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(free)
}

#[cfg(unix)]
fn free_space(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    // "" is the current folder.
    let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    // SAFETY: `path` ends with a zero; `s` is plain numbers and outlives the call.
    let s = unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        (libc::statvfs(path.as_ptr(), &mut s) == 0).then_some(s)?
    };
    #[allow(clippy::unnecessary_cast)] // the types differ between systems
    Some(s.f_bavail as u64 * s.f_frsize as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;

    #[test]
    fn free_space_is_known() {
        let t = TempDir::new();
        assert!(free_space(t.path()).unwrap() > 0);
        assert_eq!(free_space(&t.path().join("missing")), None);
    }

    fn sectors(n: u64, fill: u8) -> Vec<u8> {
        vec![fill; (n * SECTOR) as usize]
    }
    const CUE: &str = "CATALOG 0000000000000\r\nFILE \"G (Track 1).bin\" BINARY\r\n  TRACK 01 MODE1/2352\r\n    INDEX 01 00:00:00\r\n\
        FILE \"G (Track 2).bin\" BINARY\r\n  TRACK 02 AUDIO\r\n    INDEX 00 00:00:00\r\n    INDEX 01 00:00:02\r\n\
        FILE \"G (Track 3).bin\" BINARY\r\n  TRACK 03 AUDIO\r\n    FLAGS DCP\r\n    PREGAP 00:02:00\r\n    INDEX 01 00:00:00\r\n";

    fn disc() -> (TempDir, PathBuf) {
        let t = TempDir::new();
        t.put("G (Track 1).bin", sectors(80, 1));
        t.put("G (Track 2).bin", sectors(10, 2));
        t.put("G (Track 3).bin", sectors(5, 3));
        let cue = t.put("G.cue", CUE);
        (t, cue)
    }

    #[test]
    fn joins_tracks() {
        let (t, cue) = disc();
        let p = plan(&cue).unwrap();
        assert_eq!((&p.job, p.tracks, p.bytes), (&Job::Join, 3, 95 * SECTOR));
        let mut last = 0;
        assert_eq!(run(&p, &mut |n| { last = n; true }), Ok(true));
        assert_eq!(last, p.bytes);
        assert_eq!(String::from_utf8(t.read("G_mixed.cue")).unwrap(),
            "CATALOG 0000000000000\r\nFILE \"G_mixed.bin\" BINARY\r\n  TRACK 01 MODE1/2352\r\n    INDEX 01 00:00:00\r\n\
             \x20 TRACK 02 AUDIO\r\n    INDEX 00 00:01:05\r\n    INDEX 01 00:01:07\r\n\
             \x20 TRACK 03 AUDIO\r\n    FLAGS DCP\r\n    PREGAP 00:02:00\r\n    INDEX 01 00:01:15\r\n");
        assert!(t.read("G_mixed.bin") == [sectors(80, 1), sectors(10, 2), sectors(5, 3)].concat());
        assert_eq!(t.files(), ["G (Track 1).bin", "G (Track 2).bin", "G (Track 3).bin", "G.cue", "G_mixed.bin", "G_mixed.cue"]);
        for f in [&cue, &p.out_cue] {
            let again = plan(f).unwrap();
            assert_eq!((again.job, again.bytes, again.originals.unwrap().bytes), (Job::Tracks, 0, p.bytes));
        }

        put_originals_away(&p).unwrap();
        assert_eq!(t.files().iter().filter(|f| !f.starts_with(ORIGINALS)).collect::<Vec<_>>(), ["G_mixed.bin", "G_mixed.cue"]);
        assert!(t.read(".original/G.cue") == CUE.as_bytes());

        // Deleted from there too, and the empty folder goes.
        let again = plan(&p.out_cue).unwrap();
        assert_eq!(again.job, Job::Tracks);
        put_originals_away(&again).unwrap();
        assert_eq!(delete_old_files(&again, &remove, &mut |_| true), Ok(true));
        assert_eq!(t.files(), ["G_mixed.bin", "G_mixed.cue"]);
        assert!(!t.path().join(ORIGINALS).exists());
        assert_eq!(plan(&p.out_cue).unwrap_err(), Skip::Already);
    }

    fn remove(files: &[PathBuf]) -> Result<(), String> {
        files.iter().try_for_each(std::fs::remove_file).map_err(|e| e.to_string())
    }

    #[test]
    fn deletes_only_what_is_in_the_joined_file() {
        // In a subfolder, so that the playlist one folder up is out of the way of other tests.
        let (from, _) = disc();
        let t = TempDir::new();
        for f in from.files() {
            t.put(&format!("d/{f}"), from.read(&f));
        }
        t.put("d/G.srm", "save");
        let p = plan(&t.path().join("d").join("G.cue")).unwrap();
        let never = |_: &[PathBuf]| -> Result<(), String> { panic!("must not delete") };
        let refused = |p: &Plan| delete_old_files(p, &never, &mut |_| true).unwrap_err();
        assert!(refused(&p).contains("new .cue"), "not joined yet");
        run(&p, &mut |_| true).unwrap();
        let before = t.files();

        let good = t.read("d/G_mixed.bin");
        let mut changed = good.clone();
        *changed.last_mut().unwrap() ^= 1;
        for bad in [changed, [&good[..], b"x"].concat(), good[..good.len() - 1].to_vec()] {
            t.put("d/G_mixed.bin", &bad);
            assert!(refused(&p).contains("differs"));
        }
        t.put("d/G_mixed.bin", &good);
        let sheet = t.read("d/G_mixed.cue");
        t.put("d/G_mixed.cue", "broken");
        assert!(refused(&p).contains("new .cue"));
        t.put("d/G_mixed.cue", &sheet);
        for list in ["d/Both.m3u", "All.m3u"] {
            let f = t.put(list, "d/G.cue\n");
            assert!(refused(&p).contains("uses them too"), "{list}");
            std::fs::remove_file(f).unwrap();
        }
        assert_eq!(delete_old_files(&p, &never, &mut |_| false), Ok(false));
        assert!(delete_old_files(&p, &|_| Err("no bin here".into()), &mut |_| true).unwrap_err().contains("no bin here"));
        assert_eq!(t.files(), before);

        assert_eq!(delete_old_files(&p, &remove, &mut |_| true), Ok(true));
        assert_eq!(t.files(), ["d/G.srm", "d/G_mixed.bin", "d/G_mixed.cue"]);
    }

    #[test]
    fn a_stop_leaves_nothing() {
        let (t, cue) = disc();
        let before = t.files();
        assert_eq!(run(&plan(&cue).unwrap(), &mut |_| false), Ok(false));
        assert_eq!(t.files(), before);
    }

    #[test]
    fn tracks_of_two_images_stay() {
        let (t, cue) = disc();
        t.put("Other.cue", CUE);
        let p = plan(&cue).unwrap();
        run(&p, &mut |_| true).unwrap();
        assert!(put_originals_away(&p).unwrap_err().contains("Other.cue"));
        assert!(cue.exists());
    }

    #[test]
    fn marks_past_an_hour() {
        assert_eq!(frames("62:29:02"), Some(281177));
        assert_eq!(msf(281177), "62:29:02");
        for bad in ["1:2", "00:60:00", "00:00:75", "x:00:00", "00:00:00:00"] {
            assert_eq!(frames(bad), None, "{bad}");
        }
        let sheet = |m: [&str; 5]| format!("TRACK 01 MODE1/2352\nINDEX 01 {}\nTRACK 02 AUDIO\nINDEX 00 {}\nINDEX 01 {}\nTRACK 03 AUDIO\nINDEX 00 {}\nINDEX 01 {}\n", m[0], m[1], m[2], m[3], m[4]);
        let fixed = |m, data_until: &str| {
            let end = frames(data_until).unwrap();
            let t = restore_hours(&sheet(m), &mut |at| at < end).unwrap();
            marks(&t).unwrap().into_iter().map(msf).collect::<Vec<_>>()
        };
        // The hour passes inside a pregap, and between tracks.
        assert_eq!(fixed(["00:00:00", "59:59:00", "00:01:00", "02:29:02", "02:31:02"], "59:59:00"), ["00:00:00", "59:59:00", "60:01:00", "62:29:02", "62:31:02"]);
        // Nothing jumps back here, but the first audio mark points into the data track.
        assert_eq!(fixed(["00:00:00", "00:37:30", "00:39:30", "01:09:60", "01:11:60"], "60:37:30"), ["00:00:00", "60:37:30", "60:39:30", "61:09:60", "61:11:60"]);
        // Good marks stay, also when a pregap still belongs to the data.
        let good = ["00:00:00", "07:58:00", "08:00:00", "62:00:00", "62:02:00"];
        assert_eq!(fixed(good, "07:59:00"), good);
    }

    #[test]
    fn corrects_wrong_marks() {
        let (t, cue) = disc();
        run(&plan(&cue).unwrap(), &mut |_| true).unwrap();
        let good = t.read("G_mixed.cue");
        // As Multibin2bin does it: the two frames of the pregap are lost.
        let bad = String::from_utf8(good.clone()).unwrap().replace("INDEX 01 00:01:07", "INDEX 01 00:01:05");
        t.put("G_mixed.cue", &bad);
        let p = plan(&cue).unwrap();
        assert_eq!((&p.job, p.bytes), (&Job::Fix, 0));
        assert_eq!(run(&p, &mut |_| true), Ok(true));
        assert!(t.read("G_mixed.cue") == good && t.read("G_mixed.cue.old") == bad.as_bytes());
        // It also garbles the type of a track that has no pregap.
        let garbled = String::from_utf8(good.clone()).unwrap().replace("TRACK 03 AUDIO", "TRACK 03 44D58");
        t.put("G_mixed.cue", garbled);
        assert_eq!(run(&plan(&cue).unwrap(), &mut |_| true), Ok(true));
        assert!(t.read("G_mixed.cue") == good);

        // The wrong sheet can go: right after a correction, or later with or without the tracks.
        let mixed = t.path().join("G_mixed.cue");
        assert_eq!(plan(&mixed).unwrap().old_files(), (5, 95 * SECTOR));
        std::fs::remove_file(&cue).unwrap();
        let p = plan(&mixed).unwrap();
        assert_eq!((p.job, p.old_files()), (Job::Tracks, (1, 0)));
        t.put("G_mixed.cue", "broken");
        assert!(delete_old_files(&p, &remove, &mut |_| true).unwrap_err().contains("new .cue"));
        t.put("G_mixed.cue", &good);
        assert_eq!(delete_old_files(&p, &remove, &mut |_| true), Ok(true));
        assert!(!t.files().contains(&"G_mixed.cue.old".to_string()));
        assert_eq!(plan(&mixed).unwrap_err(), Skip::Already);

        t.put("G.cue", CUE);
        t.put("G_mixed.cue", &bad);
        let p = plan(&cue).unwrap();
        assert_eq!((p.job, p.old_files()), (Job::Fix, (5, 95 * SECTOR)));
        run(&p, &mut |_| true).unwrap();
        assert_eq!(delete_old_files(&p, &remove, &mut |_| true), Ok(true));
        assert_eq!(t.files(), ["G_mixed.bin", "G_mixed.cue"]);
        assert!(t.read("G_mixed.cue") == good);
        // Without the tracks there is nothing to compare with.
        t.put("G_mixed.cue", &bad);
        assert_eq!(plan(&mixed).unwrap_err(), Skip::Already);
    }

    /// Subchannel data of a sector, as CloneCD writes it.
    fn sub(track: u8, index: u8) -> Vec<u8> {
        let mut s = vec![0; 96];
        s[12..15].copy_from_slice(&[1, track, index]);
        let crc = !s[12..22].iter().fold(0u16, |crc, b| (0..8).fold(crc ^ (*b as u16) << 8, |c, _| if c & 0x8000 != 0 { c << 1 ^ 0x1021 } else { c << 1 }));
        s[22..24].copy_from_slice(&crc.to_be_bytes());
        s
    }

    /// 10 sectors of data, then two audio tracks. The second starts with a pause of 4, the third with none.
    fn clone_cd() -> (TempDir, PathBuf, String) {
        let t = TempDir::new();
        let mut data = sectors(10, 7);
        for s in data.chunks_mut(SECTOR as usize) {
            s[..12].copy_from_slice(&SYNC);
            s[15] = 1;
        }
        t.put("G.img", [data, sectors(20, 2)].concat());
        let mut q: Vec<Vec<u8>> = (0..30).map(|i| match i { 0..=9 => sub(1, 1), 10..=13 => sub(2, 0), 14..=24 => sub(2, 1), _ => sub(3, 1) }).collect();
        q[12][13] ^= 0x40; // a reading error, as real images have them
        t.put("G.sub", q.concat());
        let entry = |n: u8, point: &str, control: u8, at: i32| format!("[Entry {n}]\r\nSession=1\r\nPoint={point}\r\nADR=0x01\r\nControl=0x0{control}\r\nALBA=-150\r\nPLBA={at}\r\n");
        let text = format!("[CloneCD]\r\nVersion=3\r\n[Disc]\r\nTocEntries=6\r\nSessions=1\r\nDataTracksScrambled=0\r\n[Session 1]\r\nPreGapMode=2\r\n{}{}{}{}{}",
            entry(0, "0xa0", 4, 4350), entry(1, "0xa2", 0, 30), entry(2, "0x01", 4, 0), entry(3, "0x02", 0, 14), entry(4, "0x03", 2, 25));
        let ccd = t.put("G.ccd", &text);
        (t, ccd, text)
    }
    const CCD_CUE: &str = "FILE \"G_mixed.bin\" BINARY\r\n  TRACK 01 MODE1/2352\r\n    INDEX 01 00:00:00\r\n\
        \x20 TRACK 02 AUDIO\r\n    INDEX 00 00:00:10\r\n    INDEX 01 00:00:14\r\n  TRACK 03 AUDIO\r\n    FLAGS DCP\r\n    INDEX 01 00:00:25\r\n";

    #[test]
    fn converts_clone_cd() {
        let (t, ccd, _) = clone_cd();
        let p = plan(&ccd).unwrap();
        assert_eq!((p.job, p.tracks, p.bytes, p.old_files()), (Job::Join, 3, 30 * SECTOR, (3, 30 * SECTOR)));
        assert_eq!(p.text, CCD_CUE);
        assert_eq!(run(&p, &mut |_| true), Ok(true));
        assert!(t.read("G_mixed.bin") == t.read("G.img") && t.read("G_mixed.cue") == CCD_CUE.as_bytes());
        assert_eq!(plan(&ccd).unwrap().job, Job::Tracks);

        // Another sheet for the same .img keeps it.
        t.put("G.cue", "FILE \"G.img\" BINARY\n");
        assert!(put_originals_away(&p).unwrap_err().contains("G.cue uses them too"));
        std::fs::remove_file(t.path().join("G.cue")).unwrap();
        put_originals_away(&p).unwrap();
        assert_eq!(t.files(), [".original/G.ccd", ".original/G.img", ".original/G.sub", "G_mixed.bin", "G_mixed.cue"]);
        let p = plan(&p.out_cue).unwrap();
        assert_eq!(p.job, Job::Tracks);
        assert_eq!(delete_old_files(&p, &remove, &mut |_| true), Ok(true));
        assert_eq!(t.files(), ["G_mixed.bin", "G_mixed.cue"]);
        assert_eq!(plan(&p.out_cue).unwrap_err(), Skip::Already);
    }

    #[test]
    fn clone_cd_variants() {
        let (t, ccd, text) = clone_cd();
        let made = || plan(&ccd).map(|p| p.text);
        let no_pause = CCD_CUE.replace("    INDEX 00 00:00:10\r\n", "");
        t.put("G.sub", sub(2, 0));
        assert_eq!(made().unwrap(), no_pause, "a .sub of another length is not used");
        std::fs::remove_file(t.path().join("G.sub")).unwrap();
        assert_eq!(made().unwrap(), no_pause);
        t.put("G.ccd", format!("{text}[TRACK 2]\r\nMODE=0\r\nISRC=ABCDE1234567\r\nINDEX 0=11\r\nINDEX 1=14\r\n"));
        assert_eq!(made().unwrap(), CCD_CUE.replace("    INDEX 00 00:00:10", "    ISRC ABCDE1234567\r\n    INDEX 00 00:00:11"));

        let why = |text: String| {
            t.put("G.ccd", text);
            match made() { Err(Skip::Cannot(w)) => w, x => panic!("{x:?}") }
        };
        assert!(why(text.replace("Sessions=1", "Sessions=2")).contains("several sessions"));
        assert!(why(text.replace("Scrambled=0", "Scrambled=1")).contains("scrambled"));
        assert!(why(text.replace("PLBA=30", "PLBA=31")).contains("shorter than the disc"));
        assert!(why(text.replace("PLBA=25", "PLBA=14")).contains("tracks in its .ccd are wrong"));
        assert!(why("x".into()).contains("cannot be read"));
        assert!(why(text.replace("Control=0x02", "Control=0x04")).contains("track 3 is not raw data"));
        t.put("G.img", [0; 100]);
        assert!(why(text.clone()).contains("damaged"));
        std::fs::remove_file(t.path().join("G.img")).unwrap();
        assert!(why(text.clone()).contains("G.img is missing"));
    }

    #[test]
    fn what_cannot_be_joined() {
        let why = |t: &TempDir, f: &str| match plan(&t.path().join(f)) {
            Err(Skip::Cannot(w)) => w,
            x => panic!("{x:?}"),
        };
        let (t, _) = disc();
        t.put("one.cue", "FILE \"G (Track 1).bin\" BINARY\n  TRACK 01 MODE1/2352\n    INDEX 01 00:00:00\n");
        assert_eq!(plan(&t.path().join("one.cue")).unwrap_err(), Skip::Already);
        assert!(why(&t, "G.chd").contains("only .cue"));
        t.put("wave.cue", CUE.replacen("BINARY", "WAVE", 1));
        assert!(why(&t, "wave.cue").contains("raw"));
        t.put("iso.cue", CUE.replace("MODE1/2352", "MODE1/2048"));
        assert!(why(&t, "iso.cue").contains("MODE1/2048"));
        t.put("far.cue", CUE.replace("00:00:02", "00:30:00"));
        assert!(why(&t, "far.cue").contains("INDEX 01 00:30:00"));
        t.put("G (Track 3).bin", [0; 100]);
        assert!(why(&t, "G.cue").contains("damaged"));
        std::fs::remove_file(t.path().join("G (Track 3).bin")).unwrap();
        assert!(why(&t, "G.cue").contains("(Track 3).bin is missing"));
    }
}
