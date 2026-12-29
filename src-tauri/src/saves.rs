//! Save sync with a TortOS console.
//!
//! On the card (TortOS main.c):
//! - battery saves: `saves/<system folder>/<rom stem>.<ext>` (.srm, memory cards, VMUs…)
//! - save states:   `states/<system folder>[/<alt core>]/<rom file>.<slot>.state` plus a `.bmp`
//!   preview, slot being 1..6 or `auto`.
//!
//! On the PC a backup is a snapshot folder that mirrors those console paths:
//! `save-backups/<system>/<rom stem>/<YYYYMMDD-HHMMSS>/saves/...`, so a restore
//! puts every file back where it came from.

use crate::hare::Session;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct Remote {
    pub path: String,
    pub size: u64,
    /// Unix seconds, 0 when the console does not say.
    pub mtime: u64,
}

pub fn stem(file_name: &str) -> &str {
    match file_name.rfind('.') {
        Some(i) if i > 0 => &file_name[..i],
        _ => file_name,
    }
}

/// Does a file in `saves/<system>/` belong to this ROM?
pub fn owns_save(name: &str, rom_file: &str) -> bool {
    let s = stem(rom_file);
    name.len() > s.len() + 1 && name.starts_with(s) && name.as_bytes()[s.len()] == b'.' && !name.ends_with(".part")
}

/// Does a file in `states/<system>/` belong to this ROM?
pub fn owns_state(name: &str, rom_file: &str) -> bool {
    // DraStic (Nintendo DS on Android): <stem>_<n>.dss, plus its screenshot
    let ds = format!("{}_", stem(rom_file));
    if let Some(rest) = name.strip_prefix(&ds) {
        let num = rest.split('.').next().unwrap_or("");
        if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) && rest.contains(".dss") {
            return true;
        }
    }
    // RetroArch (Android companion): <stem>.state, .state1, .state.auto, .state1.png
    let ra = format!("{}.state", stem(rom_file));
    if name.starts_with(&ra) && !name.ends_with(".part") {
        let rest = &name[ra.len()..];
        let rest = rest.strip_suffix(".png").unwrap_or(rest);
        if rest.is_empty() || rest == ".auto" || rest.chars().all(|c| c.is_ascii_digit()) {
            return true;
        }
    }
    name.len() > rom_file.len() + 1
        && name.starts_with(rom_file)
        && name.as_bytes()[rom_file.len()] == b'.'
        && (name.ends_with(".state") || name.ends_with(".bmp"))
}

/// Two systems whose emulators keep saves by the game's id, not by file name; so does the companion:
/// - Azahar: `saves/3DS/<title id>/...` is what the game wrote, `states/3DS/<title id>.<slot>.cst` a state;
/// - PPSSPP: `saves/PSP/<disc id><name>/...`, one folder per save slot of the game, and
///   `states/PSP/<disc id>_<version>_<slot>.ppst` with a .jpg picture.
pub const N3DS: &str = "3DS";
pub const PSP: &str = "PSP";

/// (emulator, system as people call it) for those systems.
pub fn by_id(system: &str) -> Option<(&'static str, &'static str)> {
    match system {
        N3DS => Some(("Azahar", "Nintendo 3DS")),
        PSP => Some(("PPSSPP", "PSP")),
        // By its own names for the games, see scummvm::group.
        crate::scummvm::FOLDER => Some(("ScummVM", "ScummVM")),
        _ => None,
    }
}

/// The game a file in `saves/` or `states/` of those systems belongs to.
pub fn title_of(path: &str) -> Option<String> {
    let mut parts = path.splitn(3, '/');
    let (kind, system, rest) = (parts.next()?, parts.next()?, parts.next()?);
    let id = match (kind, system) {
        ("saves", N3DS) => rest.split_once('/')?.0,
        ("states", N3DS) => rest.strip_suffix(".cst")?.split_once('.')?.0,
        ("saves", PSP) => rest.split_once('/')?.0.get(..9)?,
        ("states", PSP) if rest.ends_with(".ppst") || rest.ends_with(".jpg") => rest.split_once('_')?.0,
        _ => return None,
    };
    let good = if system == PSP { crate::psp::is_id(id) } else { id.len() == 16 && id.chars().all(|c| c.is_ascii_hexdigit()) };
    good.then(|| id.to_uppercase())
}

pub fn is_root_save(path: &str) -> bool {
    path.starts_with("saves/") && path.matches('/').count() == 1
}

pub fn files_for(all: &[Remote], rom_file: &str) -> Vec<Remote> {
    all.iter()
        .filter(|r| {
            let name = r.path.rsplit('/').next().unwrap_or("");
            if r.path.starts_with("saves/") {
                owns_save(name, rom_file)
            } else {
                owns_state(name, rom_file)
            }
        })
        .cloned()
        .collect()
}

async fn list_files(s: &Session, dir: &str) -> Result<(Vec<Remote>, Vec<String>), String> {
    match s.list(dir).await {
        Ok(entries) => {
            let mut files = Vec::new();
            let mut dirs = Vec::new();
            for e in entries {
                let p = if e.path.is_empty() { format!("{dir}/{}", e.name) } else { e.path.trim_start_matches('/').to_string() };
                if e.dir {
                    dirs.push(p);
                } else {
                    files.push(Remote { path: p, size: e.size, mtime: e.mtime });
                }
            }
            Ok((files, dirs))
        }
        Err(e) if e.contains("not found") => Ok((Vec::new(), Vec::new())),
        Err(e) => Err(e),
    }
}

/// Battery saves lying directly in `saves/`: older TortOS builds keep them flat there,
/// newer ones in one folder per system.
pub async fn root_saves(s: &Session) -> Result<Vec<Remote>, String> {
    Ok(list_files(s, "saves").await?.0)
}

/// Every save and state file of one system on the console (not counting `saves/` itself).
pub async fn console_files(s: &Session, folder: &str) -> Result<Vec<Remote>, String> {
    if by_id(folder).is_some() {
        // A save is a folder of files there, as deep as the game likes.
        let mut out = list_files(s, &format!("states/{folder}")).await?.0;
        let mut dirs = vec![format!("saves/{folder}")];
        while let Some(d) = dirs.pop() {
            let (files, more) = list_files(s, &d).await?;
            out.extend(files);
            dirs.extend(more.into_iter().filter(|d| d.matches('/').count() < 12));
        }
        return Ok(out);
    }
    let (mut out, _) = list_files(s, &format!("saves/{folder}")).await?;
    let (states, subdirs) = list_files(s, &format!("states/{folder}")).await?;
    out.extend(states);
    // States of a second core live one folder deeper.
    for d in subdirs {
        let (more, _) = list_files(s, &d).await?;
        out.extend(more);
    }
    Ok(out)
}

/// Safe local path for a console path (no `..`, no absolute parts).
pub fn local_path(root: &Path, remote: &str) -> PathBuf {
    let mut p = root.to_path_buf();
    for part in remote.split('/').filter(|x| !x.is_empty() && *x != "." && *x != "..") {
        p.push(part);
    }
    p
}

pub fn snapshot_dir(backups: &Path, system: &str, rom_file: &str) -> PathBuf {
    let base = backups.join(system).join(stem(rom_file));
    let ts = chrono_like_stamp(crate::db::now());
    let mut dir = base.join(&ts);
    let mut n = 2;
    while dir.exists() {
        dir = base.join(format!("{ts}-{n}"));
        n += 1;
    }
    dir
}

/// `YYYYMMDD-HHMMSS` in UTC, without pulling in a date crate.
pub fn chrono_like_stamp(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil-from-days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// Same files with the same bytes as an existing snapshot?
pub fn same_as(dir: &Path, files: &[(String, Vec<u8>)]) -> bool {
    let listed: Vec<String> = walk(dir).into_iter().map(|(rel, _)| rel).collect();
    if listed.len() != files.len() {
        return false;
    }
    files.iter().all(|(remote, data)| std::fs::read(local_path(dir, remote)).map_or(false, |b| &b == data))
}

/// FNV-1a, to tell versions of a file apart. Nothing is deleted on its word.
pub fn hash(data: &[u8]) -> String {
    let h = data.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3));
    format!("{h:016x}")
}

/// Files of a snapshot as (console path, local path).
pub fn walk(dir: &Path) -> Vec<(String, PathBuf)> {
    fn go(base: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    go(base, &p, out);
                } else if let Ok(rel) = p.strip_prefix(base) {
                    let rel = rel.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect::<Vec<_>>().join("/");
                    out.push((rel, p));
                }
            }
        }
    }
    let mut out = Vec::new();
    go(dir, dir, &mut out);
    out.sort();
    out
}

/// The newest snapshot from a console, to take from it what did not change there since.
pub struct Before {
    pub dir: PathBuf,
    /// When it was made, in Unix seconds.
    pub at: i64,
    /// Console path -> hash of the copy. None for saves of games that are not in the library: those have none.
    pub hashes: Option<HashMap<String, String>>,
}

impl Before {
    /// The copy of this file, if the console's file still has its size and time. TortOS tells no times.
    fn unchanged(&self, f: &Remote) -> Option<Vec<u8>> {
        // Written while that backup ran, it can have changed again within the same second (two on some SD cards).
        if f.mtime == 0 || self.at.abs_diff(f.mtime as i64) < 60 {
            return None;
        }
        let p = local_path(&self.dir, &f.path);
        let m = p.metadata().ok()?;
        let time = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
        if m.len() != f.size || time != f.mtime {
            return None;
        }
        let data = std::fs::read(p).ok()?;
        // A copy that someone changed is not what is on the console.
        self.hashes.as_ref().is_none_or(|h| h.get(&f.path).is_some_and(|h| *h == hash(&data))).then_some(data)
    }
}

/// All these files, and how many of them had to be downloaded.
pub async fn fetch(s: &Session, files: &[Remote], before: Option<&Before>) -> Result<(Vec<(String, Vec<u8>)>, usize), String> {
    let mut out = Vec::new();
    let mut downloaded = 0;
    for f in files {
        if let Some(b) = before.and_then(|b| b.unchanged(f)) {
            out.push((f.path.clone(), b));
        } else if let Some(b) = s.download(&f.path).await? {
            out.push((f.path.clone(), b));
            downloaded += 1;
        }
    }
    Ok((out, downloaded))
}

/// Files that are the same in the snapshot `before` become hard links to it, so they take no more space.
/// `times` are the console's (0: unknown): a link shares its time, so that has to be the same too.
pub fn write_snapshot_after(dir: &Path, files: &[(String, Vec<u8>)], before: &Path, times: &[Remote]) -> Result<u64, String> {
    let mut changed = Vec::new();
    for (remote, data) in files {
        let (old, new) = (local_path(before, remote), local_path(dir, remote));
        let time = times.iter().find(|t| t.path == *remote).map_or(0, |t| t.mtime);
        let same_time = || {
            let m = old.metadata().ok()?.modified().ok()?;
            Some(m.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() == time)
        };
        let linked = (time == 0 || same_time() == Some(true))
            && std::fs::read(&old).is_ok_and(|b| b == *data)
            && new.parent().is_some_and(|p| std::fs::create_dir_all(p).is_ok())
            && std::fs::hard_link(&old, &new).is_ok();
        if !linked {
            changed.push((remote.clone(), data.clone()));
        }
    }
    write_snapshot(dir, &changed)?;
    Ok(files.iter().map(|f| f.1.len() as u64).sum())
}

pub fn write_snapshot(dir: &Path, files: &[(String, Vec<u8>)]) -> Result<u64, String> {
    let mut bytes = 0;
    for (remote, data) in files {
        let p = local_path(dir, remote);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&p, data).map_err(|e| format!("{}: {e}", p.display()))?;
        bytes += data.len() as u64;
    }
    Ok(bytes)
}

/// Keep the console's file times on the copies: they tell which emulator's save is newer.
pub fn set_times(dir: &Path, files: &[Remote]) {
    for f in files.iter().filter(|f| f.mtime > 0) {
        if let Ok(h) = std::fs::OpenOptions::new().write(true).open(local_path(dir, &f.path)) {
            let _ = h.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(f.mtime));
        }
    }
}

/// Group a system's console files by which library ROM they belong to.
pub fn group_by_rom<'a>(all: &[Remote], roms: &[&'a str]) -> (HashMap<&'a str, Vec<Remote>>, Vec<Remote>) {
    let mut by: HashMap<&str, Vec<Remote>> = HashMap::new();
    let mut other = Vec::new();
    'f: for r in all {
        let name = r.path.rsplit('/').next().unwrap_or("");
        for rom in roms {
            let mine = if r.path.starts_with("saves/") { owns_save(name, rom) } else { owns_state(name, rom) };
            if mine {
                by.entry(*rom).or_default().push(r.clone());
                continue 'f;
            }
        }
        other.push(r.clone());
    }
    (by, other)
}

/// The same for games whose saves go by id, given as (file name, id). Two files of one game share its saves.
pub fn group_by_title<'a>(all: &[Remote], games: &[(&'a str, Option<&str>)]) -> (HashMap<&'a str, Vec<Remote>>, Vec<Remote>) {
    let mut by: HashMap<&str, Vec<Remote>> = HashMap::new();
    let mut other = Vec::new();
    for r in all {
        let id = title_of(&r.path);
        let owners: std::collections::HashSet<&str> = games.iter().filter(|g| id.is_some() && g.1 == id.as_deref()).map(|g| g.0).collect();
        if owners.is_empty() {
            other.push(r.clone());
        }
        for o in owners {
            by.entry(o).or_default().push(r.clone());
        }
    }
    (by, other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ownership() {
        assert!(owns_state("Pokemon Black (USA)_0.dss", "Pokemon Black (USA).nds"));
        assert!(owns_state("Pokemon Black (USA)_3.dss.bmp", "Pokemon Black (USA).nds"));
        assert!(!owns_state("Pokemon Black (USA)_x.dss", "Pokemon Black (USA).nds"));
        // RetroArch names (Android companion)
        assert!(owns_state("Super Metroid (USA).state", "Super Metroid (USA).sfc"));
        assert!(owns_state("Super Metroid (USA).state1", "Super Metroid (USA).sfc"));
        assert!(owns_state("Super Metroid (USA).state.auto", "Super Metroid (USA).sfc"));
        assert!(owns_state("Super Metroid (USA).state12.png", "Super Metroid (USA).sfc"));
        assert!(!owns_state("Super Metroid (USA).statex", "Super Metroid (USA).sfc"));
        assert!(!owns_state("Super Metroid (USA) 2.state1", "Super Metroid (USA).sfc"));
        assert!(owns_save("Sonic.srm", "Sonic.md"));
        assert!(!owns_save("Sonic 2.srm", "Sonic.md"));
        assert!(owns_save("Deep Fear (Disc 1).A1.bin", "Deep Fear (Disc 1).cue"));
        assert!(!owns_save("Sonic.srm.part", "Sonic.md"));
        assert!(owns_state("Sonic.md.auto.state", "Sonic.md"));
        assert!(owns_state("Sonic.md.3.bmp", "Sonic.md"));
        assert!(!owns_state("Sonic.md.cfg", "Sonic.md"));
        assert!(!owns_state("Sonic.smd.1.state", "Sonic.md"));
    }

    #[test]
    fn grouping() {
        let r = |p: &str| Remote { path: p.into(), size: 1, mtime: 0 };
        let all = vec![r("saves/Genesis/Sonic.srm"), r("states/Genesis/Sonic.md.1.state"), r("states/Genesis/picodrive/Sonic.md.auto.state"), r("saves/Genesis/Other.srm"),
                       r("saves/Road Rash (USA)_mixed.srm")];
        let (by, other) = group_by_rom(&all, &["Sonic.md", "Road Rash (USA)_mixed.cue"]);
        assert_eq!(by["Sonic.md"].len(), 3);
        assert_eq!(by["Road Rash (USA)_mixed.cue"].len(), 1);
        assert_eq!(other.len(), 1);
        assert!(is_root_save("saves/Road Rash (USA)_mixed.srm"));
        assert!(!is_root_save("saves/Genesis/Sonic.srm"));
    }

    #[test]
    fn titles() {
        let id = Some("00040000001BFB00".to_string());
        assert_eq!(title_of("saves/3DS/00040000001bfb00/00000001/profile0/samus.bmssv"), id);
        assert_eq!(title_of("states/3DS/00040000001BFB00.01.cst"), id);
        assert_eq!(title_of("states/3DS/00040000001BFB00.01.cst.part"), None);
        assert_eq!(title_of("saves/3DS/Metroid.srm"), None);
        assert_eq!(title_of("saves/SNES/00040000001BFB00/x"), None);
        let psp = Some("UCES00422".to_string());
        assert_eq!(title_of("saves/PSP/UCES00422DATA01/PARAM.SFO"), psp);
        assert_eq!(title_of("states/PSP/UCES00422_1.00_0.ppst"), psp);
        assert_eq!(title_of("states/PSP/UCES00422_1.00_0.jpg"), psp);
        assert_eq!(title_of("saves/PSP/.nomedia"), None);
        assert_eq!(title_of("saves/PSP/SHORT/x"), None);
        let all: Vec<Remote> = ["saves/3DS/00040000001BFB00/a", "saves/3DS/0004000000033600/a", "saves/Flat.srm"]
            .map(|p| Remote { path: p.into(), size: 1, mtime: 0 })
            .into();
        let (by, other) = group_by_title(&all, &[("M.cia", id.as_deref()), ("M.cci", id.as_deref()), ("M.cia", id.as_deref()), ("broken.cia", None)]);
        assert_eq!((by["M.cia"].len(), by["M.cci"].len(), by.len(), other.len()), (1, 1, 2, 2));
    }

    #[test]
    fn stamps_and_paths() {
        assert_eq!(chrono_like_stamp(0), "19700101-000000");
        assert_eq!(chrono_like_stamp(1_797_698_565), "20261219-164245");
        let p = local_path(Path::new("/b"), "saves/../x/./Sonic.srm");
        assert_eq!(p, Path::new("/b/saves/x/Sonic.srm"));
    }

    #[test]
    fn snapshots_compare() {
        let dir = std::env::temp_dir().join(format!("rl-snap-{}", std::process::id()));
        let files = vec![("saves/Genesis/Sonic.srm".to_string(), vec![1u8, 2, 3])];
        assert_eq!(write_snapshot(&dir, &files).unwrap(), 3);
        assert!(same_as(&dir, &files));
        assert!(!same_as(&dir, &[("saves/Genesis/Sonic.srm".to_string(), vec![9u8])]));
        assert_eq!(walk(&dir)[0].0, "saves/Genesis/Sonic.srm");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
