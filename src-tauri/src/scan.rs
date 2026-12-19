//! Walks the ROM folder on the PC and syncs it into the `games` table.

use crate::systems::{self, System};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Serialize, Default)]
pub struct ScanResult {
    pub found: usize,
    pub added: usize,
    pub missing: usize,
    pub covers: usize,
    pub skipped_unknown: usize,
}

/// Folders that hold artwork / metadata rather than games.
const SKIP_DIRS: &[&str] = &["imgs", "images", "media", "boxart", "covers", "snaps", "screenshots", "manuals", "saves", "states", "bios"];
const COVER_DIRS: &[&str] = &[".media", "Imgs", "imgs", "images", "boxart", "covers", "media"];
const COVER_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp"];

/// "Contra (USA) [!]" -> "Contra"
pub fn clean_title(stem: &str) -> String {
    let mut out = String::new();
    let mut depth = 0i32;
    for c in stem.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1).max(0),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let t = out.replace('_', " ");
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() {
        stem.to_string()
    } else {
        t
    }
}

fn ext_of(p: &Path) -> Option<String> {
    p.extension().map(|e| e.to_string_lossy().to_lowercase())
}

/// Decide which system a file belongs to: nearest ancestor folder whose name
/// matches a system, otherwise a unique extension.
fn detect_system(root: &Path, file: &Path, ext: &str) -> Option<&'static System> {
    let mut dir = file.parent();
    while let Some(d) = dir {
        if d == root || !d.starts_with(root) {
            break;
        }
        if let Some(s) = d.file_name().and_then(|n| systems::by_dir_name(&n.to_string_lossy())) {
            return Some(s);
        }
        dir = d.parent();
    }
    systems::by_ext(ext)
}

pub fn find_cover(file: &Path) -> Option<PathBuf> {
    let dir = file.parent()?;
    let stem = file.file_stem()?.to_string_lossy().to_string();
    let mut dirs: Vec<PathBuf> = COVER_DIRS.iter().map(|d| dir.join(d)).collect();
    dirs.push(dir.to_path_buf());
    for d in dirs {
        for e in COVER_EXTS {
            let c = d.join(format!("{stem}.{e}"));
            if c.is_file() && c != file {
                return Some(c);
            }
        }
    }
    None
}

/// Files that are part of another entry (bins behind a .cue / .gdi) are hidden.
fn is_companion(file: &Path, ext: &str) -> bool {
    if ext != "bin" && ext != "img" && ext != "raw" {
        return false;
    }
    let Some(dir) = file.parent() else { return false };
    let Some(name) = file.file_name().map(|n| n.to_string_lossy().to_string()) else { return false };
    // A .cue/.gdi/.ccd in the same folder that references this file, or shares its stem.
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            match ext_of(&p).as_deref() {
                Some("cue") | Some("gdi") | Some("ccd") => {
                    if p.file_stem() == file.file_stem() {
                        return true;
                    }
                    if let Ok(txt) = std::fs::read_to_string(&p) {
                        if txt.contains(&name) {
                            return true;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    false
}

pub fn scan(conn: &mut Connection, root: &Path) -> rusqlite::Result<ScanResult> {
    let mut res = ScanResult::default();
    let mut seen: HashSet<String> = HashSet::new();
    let now = crate::db::now();
    let tx = conn.transaction()?;
    let existing: Vec<(i64, String)> = {
        let mut st = tx.prepare("SELECT id, path FROM games")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let known: HashSet<&str> = existing.iter().map(|(_, p)| p.as_str()).collect();
    {
        let mut ins = tx.prepare(
            "INSERT INTO games(path, file_name, title, system, size, cover, added_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(path) DO UPDATE SET size=excluded.size, missing=0,
               cover=COALESCE(games.cover, excluded.cover)",
        )?;
        let walker = WalkDir::new(root).max_depth(6).into_iter().filter_entry(|e| {
            if e.depth() == 0 || !e.file_type().is_dir() {
                return true;
            }
            let n = e.file_name().to_string_lossy().to_lowercase();
            !n.starts_with('.') && !SKIP_DIRS.contains(&n.as_str())
        });
        for entry in walker.flatten() {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            let Some(ext) = ext_of(path) else { continue };
            if !systems::is_known_ext(&ext) {
                continue;
            }
            let sys = detect_system(root, path, &ext);
            // png is only a game on the PICO-8 shelf; elsewhere it's artwork.
            if ext == "png" && sys.map(|s| s.folder) != Some("Pico-8") {
                continue;
            }
            if let Some(s) = sys {
                if !s.exts.contains(&ext.as_str()) {
                    continue;
                }
            } else {
                res.skipped_unknown += 1;
            }
            if is_companion(path, &ext) {
                continue;
            }
            let p = path.to_string_lossy().to_string();
            let file_name = path.file_name().unwrap().to_string_lossy().to_string();
            let stem = path.file_stem().unwrap().to_string_lossy().to_string();
            let size = entry.metadata().map(|m| m.len() as i64).unwrap_or(0);
            let cover = find_cover(path).map(|c| c.to_string_lossy().to_string());
            if cover.is_some() {
                res.covers += 1;
            }
            ins.execute(params![p, file_name, clean_title(&stem), sys.map(|s| s.folder), size, cover, now])?;
            if !known.contains(p.as_str()) {
                res.added += 1;
            }
            seen.insert(p);
            res.found += 1;
        }
    }
    // Mark games under this root that are gone.
    let root_s = root.to_string_lossy().to_string();
    for (id, path) in &existing {
        if seen.contains(path) {
            continue;
        }
        if path.starts_with(&root_s) || !Path::new(path).exists() {
            tx.execute("UPDATE games SET missing=1 WHERE id=?1", [id])?;
            res.missing += 1;
        }
    }
    tx.commit()?;
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn titles() {
        assert_eq!(clean_title("Contra (USA) [!]"), "Contra");
        assert_eq!(clean_title("Final_Fantasy_VI (Japan) (Rev 1)"), "Final Fantasy VI");
        assert_eq!(clean_title("(prototype)"), "(prototype)");
    }

    #[test]
    fn scans_folder() {
        let tmp = std::env::temp_dir().join(format!("rl-scan-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("snes/Imgs")).unwrap();
        fs::create_dir_all(tmp.join("PSX/FF7")).unwrap();
        fs::create_dir_all(tmp.join("misc")).unwrap();
        fs::write(tmp.join("snes/Chrono Trigger (USA).sfc"), b"x").unwrap();
        fs::write(tmp.join("snes/Imgs/Chrono Trigger (USA).png"), b"x").unwrap();
        fs::write(tmp.join("snes/readme.txt"), b"x").unwrap();
        fs::write(tmp.join("PSX/FF7/ff7.cue"), b"FILE \"ff7 (Track 1).bin\" BINARY").unwrap();
        fs::write(tmp.join("PSX/FF7/ff7 (Track 1).bin"), b"x").unwrap();
        fs::write(tmp.join("misc/Metroid Fusion.gba"), b"x").unwrap();
        let mut c = crate::db::open(Path::new(":memory:")).unwrap();
        let r = scan(&mut c, &tmp).unwrap();
        assert_eq!(r.found, 3, "{r:?}");
        assert_eq!(r.added, 3);
        assert_eq!(r.covers, 1);
        let games = crate::db::list_games(&c).unwrap();
        let ct = games.iter().find(|g| g.title == "Chrono Trigger").unwrap();
        assert_eq!(ct.system.as_deref(), Some("SNES"));
        assert!(ct.cover.is_some());
        assert_eq!(games.iter().find(|g| g.file_name == "ff7.cue").unwrap().system.as_deref(), Some("PlayStation"));
        assert_eq!(games.iter().find(|g| g.title == "Metroid Fusion").unwrap().system.as_deref(), Some("Game Boy Advance"));
        // Rescan after deletion marks missing, keeps user data.
        fs::remove_file(tmp.join("misc/Metroid Fusion.gba")).unwrap();
        let r = scan(&mut c, &tmp).unwrap();
        assert_eq!((r.found, r.added, r.missing), (2, 0, 1));
        fs::remove_dir_all(&tmp).unwrap();
    }
}
