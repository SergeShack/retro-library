//! Walks the ROM folder on the PC and syncs it into the `games` table.

use crate::playlists;
use crate::scummvm;
use crate::systems::{self, System};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Serialize, Default)]
pub struct ScanResult {
    pub found: usize,
    pub added: usize,
    pub missing: usize,
    pub covers: usize,
    pub skipped_unknown: usize,
    pub removed: usize,
    /// Library folders that aren't reachable right now.
    pub offline: Vec<String>,
}

/// Folders that hold artwork / metadata rather than games.
const SKIP_DIRS: &[&str] = &["imgs", "images", "media", "boxart", "covers", "snaps", "screenshots", "manuals", "walkthroughs", "saves", "states", "bios"];
const COVER_DIRS: &[&str] = &[".media", "Imgs", "imgs", "images", "boxart", "covers", "media"];
const COVER_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp"];

/// What people and tools add to a file name that is not part of the game's name:
/// "Game (USA)_mixed", "Game (USA)_track01", "Game_patched", "Game_v1.1", "Game - Copy".
pub fn strip_suffixes(stem: &str) -> &str {
    const WORDS: &[&str] = &["_mixed", " (mixed)", " mixed", "_fixed", " (fixed)", "_patched", " (patched)", " - copy", "_copy"];
    const NUMBERED: &[&str] = &["_track", "_track ", "_track_", " (track ", "_v"];
    let cut = |t: &str, end: &str| {
        let at = t.len().checked_sub(end.len()).filter(|at| *at > 0)?;
        t.get(at..)?.eq_ignore_ascii_case(end).then_some(at)
    };
    let mut t = stem.trim_end();
    loop {
        let plain = t.trim_end_matches('_');
        let number = plain.strip_suffix(')').unwrap_or(plain);
        let before = number.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
        let at = WORDS.iter().find_map(|w| cut(plain, w)).or_else(|| {
            let numbered = before.len() < number.len();
            NUMBERED.iter().filter(|w| numbered && w.contains('(') == (number.len() < plain.len())).find_map(|w| cut(before, w))
        });
        match at {
            Some(at) => t = plain[..at].trim_end(),
            None if plain.is_empty() => return t,
            None => return plain,
        }
    }
}

/// "Contra (USA) [!]" -> "Contra"
pub fn clean_title(stem: &str) -> String {
    let stem = strip_suffixes(stem);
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
/// matches a system, otherwise a unique extension. Last come the folders the library folder
/// itself is in, so "SegaGenesis/new" can be added on its own.
pub fn detect_system(root: &Path, file: &Path, ext: &str) -> Option<&'static System> {
    let mut dir = file.parent();
    while let Some(d) = dir {
        if !d.starts_with(root) {
            break;
        }
        if let Some(s) = d.file_name().and_then(|n| systems::by_dir_name(&n.to_string_lossy())) {
            return Some(s);
        }
        if d == root {
            break;
        }
        dir = d.parent();
    }
    systems::by_ext(ext).or_else(|| {
        let mut above = root.ancestors().skip(1).filter_map(|d| systems::by_dir_name(&d.file_name()?.to_string_lossy()));
        above.next().filter(|s| s.exts.contains(&ext))
    })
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
                    if let Some(txt) = read_sheet(&p) {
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

struct Cand {
    path: PathBuf,
    ext: String,
    sys: &'static System,
    size: i64,
}

/// Disc descriptors, best first: a playlist wins over its discs, chd over cue, cue over ccd…
const DISC_PRIORITY: &[&str] = &["m3u", "chd", "cue", "gdi", "cdi", "ccd", "mds", "pbp", "iso", "img", "toc"];

fn norm_key(name: &str) -> String {
    let stem = Path::new(name).file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    let stem = stem.trim_end_matches("_mixed").trim_end_matches(" (mixed)").trim();
    stem.to_string()
}

/// The text of a .cue/.gdi/.m3u. Old ones are often not UTF-8.
fn read_sheet(path: &Path) -> Option<String> {
    std::fs::read(path).ok().map(|b| String::from_utf8_lossy(&b).trim_start_matches('\u{feff}').to_string())
}

fn quoted(line: &str) -> Option<&str> {
    let (a, b) = (line.find('"')?, line.rfind('"')?);
    (b > a).then(|| &line[a + 1..b])
}

/// The files of a CloneCD (.ccd) or Alcohol (.mds) image: they have its name and another extension.
/// The disc itself is listed even if it is missing, the subchannel data (.sub) only if it is there.
fn image_parts(path: &Path, disc: &str, extra: Option<&str>) -> Vec<String> {
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let names: Vec<String> = path.parent().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    let find = |ext: &str| {
        let want = format!("{stem}.{ext}");
        let lower = want.to_lowercase();
        names.iter().find(|n| **n == want).or_else(|| names.iter().find(|n| n.to_lowercase() == lower)).cloned().ok_or(want)
    };
    let mut out = vec![find(disc).unwrap_or_else(|missing| missing)];
    out.extend(extra.and_then(|e| find(e).ok()));
    out
}

/// Files a .cue, .gdi, .m3u, .ccd or .mds needs, relative to its folder. Empty for anything else.
pub fn referenced(path: &Path) -> Vec<String> {
    let ext = ext_of(path).unwrap_or_default();
    match ext.as_str() {
        "ccd" => return image_parts(path, "img", Some("sub")),
        "mds" => return image_parts(path, "mdf", None),
        _ => {}
    }
    if !matches!(ext.as_str(), "cue" | "gdi" | "m3u") {
        return vec![];
    }
    let text = read_sheet(path).unwrap_or_default();
    let lines = text.lines().map(str::trim);
    match ext.as_str() {
        "cue" => lines.filter(|l| l.get(..4).is_some_and(|w| w.eq_ignore_ascii_case("FILE"))).filter_map(quoted).map(String::from).collect(),
        "gdi" => lines.skip(1).filter_map(|l| quoted(l).or_else(|| l.split_whitespace().nth(4))).map(String::from).collect(),
        _ => lines.filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from).collect(),
    }
}

fn dedupe_discs(mut cands: Vec<Cand>) -> Vec<Cand> {
    let rank = |c: &Cand| DISC_PRIORITY.iter().position(|e| *e == c.ext);
    // "Game_mixed.cue" holds all tracks in one file, which every emulator can read: better than "Game.cue".
    let one_file = |c: &Cand| {
        let mixed = c.path.file_stem().is_some_and(|s| s.to_string_lossy().to_lowercase().ends_with("_mixed"));
        mixed && matches!(&referenced(&c.path)[..], [f] if c.path.with_file_name(f).is_file())
    };
    cands.sort_by_cached_key(|c| (rank(c).unwrap_or(usize::MAX), !one_file(c), c.path.as_os_str().len()));
    let mut claimed: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for c in cands {
        if rank(&c).is_none() {
            out.push(c); // cartridge ROM / archive: always its own game
            continue;
        }
        let name = c.path.file_name().unwrap().to_string_lossy().to_string();
        let mut keys = vec![norm_key(&name)];
        for r in referenced(&c.path) {
            let file = r.rsplit(['/', '\\']).next().unwrap_or(&r).to_string();
            keys.push(norm_key(&file));
            // An .m3u also claims its discs' own track files.
            if c.ext == "m3u" {
                let disc = c.path.parent().unwrap().join(&r);
                keys.extend(referenced(&disc).iter().map(|f| norm_key(f)));
            }
        }
        if keys.iter().any(|k| claimed.contains(k)) {
            continue;
        }
        claimed.extend(keys);
        out.push(c);
    }
    out
}

/// Makes one game of the discs that belong together: those an .m3u in another folder lists, and
/// those only their names tell, which get an .m3u of the app's own.
fn join_discs(conn: &Connection, root: &Path, groups: &mut Vec<Vec<Cand>>, ours: &[PathBuf]) -> rusqlite::Result<()> {
    // By name without the extension: a playlist with the .cue of a disc covers its .chd too.
    let key = |p: &Path| {
        let dir = p.parent().map(|d| d.to_string_lossy().replace('\\', "/").to_lowercase()).unwrap_or_default();
        (dir, norm_key(&p.file_name().unwrap_or_default().to_string_lossy()))
    };
    let listed: HashSet<(String, String)> = groups.iter().flatten().filter(|c| c.ext == "m3u").flat_map(|c| playlists::discs_of(&c.path)).map(|d| key(&d)).collect();
    groups.iter_mut().for_each(|g| g.retain(|c| c.ext == "m3u" || !listed.contains(&key(&c.path))));

    let cands: Vec<&Cand> = groups.iter().flatten().filter(|c| c.sys.exts.contains(&"m3u")).collect();
    let images: Vec<(&Path, &str)> = cands.iter().map(|c| (c.path.as_path(), c.sys.folder)).collect();
    let mut made: Vec<Cand> = Vec::new();
    let mut inside: HashSet<PathBuf> = HashSet::new();
    for l in playlists::find(root, &images) {
        if let Err(e) = playlists::write(conn, &l.path, &l.text) {
            crate::applog::log!("no playlist {}: {e}", l.path.display());
            continue;
        }
        let size = playlists::size_with_files(&l.path);
        made.push(Cand { path: l.path, ext: "m3u".into(), sys: cands[l.discs[0]].sys, size });
        inside.extend(l.discs.iter().map(|i| cands[*i].path.clone()));
    }
    for old in ours.iter().filter(|o| !made.iter().any(|m| m.path == **o)) {
        playlists::remove(conn, old)?;
    }
    groups.iter_mut().for_each(|g| g.retain(|c| !inside.contains(&c.path)));
    groups.push(made);
    Ok(())
}

#[derive(serde::Serialize, Clone, Debug)]
pub struct ScanProgress {
    /// "walk" while looking through folders, "index" while adding games.
    pub phase: &'static str,
    pub done: usize,
    pub total: usize,
    /// Files looked at so far (walk) / the game being added (index).
    pub label: String,
    pub found: usize,
}

#[allow(dead_code)]
pub fn scan(conn: &mut Connection, roots: &[PathBuf]) -> rusqlite::Result<ScanResult> {
    scan_with(conn, roots, &mut |_| {})
}

pub fn scan_with(conn: &mut Connection, roots: &[PathBuf], progress: &mut dyn FnMut(ScanProgress)) -> rusqlite::Result<ScanResult> {
    let mut res = ScanResult::default();
    let mut files_seen = 0usize;
    let mut cands_seen = 0usize;
    let mut last_tick = std::time::Instant::now();
    let mut seen: HashSet<String> = HashSet::new();
    let now = crate::db::now();
    let tx = conn.transaction()?;
    let existing: Vec<(i64, String)> = {
        // Android apps come from a handheld, not from the library folders.
        let mut st = tx.prepare("SELECT id, path FROM games WHERE path NOT LIKE 'android://%'")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let known: HashSet<&str> = existing.iter().map(|(_, p)| p.as_str()).collect();
    // The same game in the same folder: names differ only in what strip_suffixes drops, or in the extension.
    let name_key = |p: &Path| Some((p.parent()?.to_path_buf(), strip_suffixes(&p.file_stem()?.to_string_lossy()).to_lowercase()));
    let mut renamed: HashSet<i64> = HashSet::new();
    {
        let mut ins = tx.prepare(
            "INSERT INTO games(path, file_name, title, system, size, cover, added_at, title_id, encrypted, manual, discs, walkthrough)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(path) DO UPDATE SET size=excluded.size, missing=0, title_id=excluded.title_id, encrypted=excluded.encrypted, discs=excluded.discs,
               cover=COALESCE(games.cover, excluded.cover), manual=COALESCE(excluded.manual, games.manual),
               walkthrough=COALESCE(excluded.walkthrough, games.walkthrough)",
        )?;
        // A root that isn't there (unplugged drive) is skipped, and its games are left alone.
        let online: Vec<&PathBuf> = roots.iter().filter(|r| r.is_dir()).collect();
        res.offline = roots.iter().filter(|r| !r.is_dir()).map(|r| r.to_string_lossy().to_string()).collect();
        for root in &online {
        let root: &Path = root.as_path();
        let mut walker = WalkDir::new(root).max_depth(8).into_iter().filter_entry(|e| {
            if e.depth() == 0 || !e.file_type().is_dir() {
                return true;
            }
            let n = e.file_name().to_string_lossy().to_lowercase();
            !n.starts_with('.') && !SKIP_DIRS.contains(&n.as_str())
        });
        // Collect candidates first, grouped by folder, so duplicate images of one
        // disc (.cue + _mixed.cue, .ccd + .cue, discs behind an .m3u) collapse to one entry.
        let mut by_dir: BTreeMap<PathBuf, Vec<Cand>> = BTreeMap::new();
        // Playlists the app made itself are worked out anew: the discs may have changed.
        let mut ours: Vec<PathBuf> = Vec::new();
        while let Some(entry) = walker.next() {
            let Ok(entry) = entry else { continue };
            if entry.file_type().is_dir() && scummvm::holds_games(entry.path()) {
                walker.skip_current_dir();
                for path in scummvm::games_in(entry.path(), &|n| SKIP_DIRS.contains(&n)) {
                    let size = scummvm::files_of(&path).iter().filter_map(|(_, f)| f.metadata().ok()).map(|m| m.len() as i64).sum();
                    let Some(sys) = systems::by_dir_name(scummvm::FOLDER) else { continue };
                    cands_seen += 1;
                    // A folder may be called "Game v1.2": what is after the dot is no extension.
                    by_dir.entry(path.parent().unwrap().to_path_buf()).or_default().push(Cand { path, ext: String::new(), sys, size });
                }
                continue;
            }
            if !entry.file_type().is_file() {
                continue;
            }
            files_seen += 1;
            if last_tick.elapsed().as_millis() >= 60 {
                last_tick = std::time::Instant::now();
                let dir = entry.path().parent().and_then(|d| d.strip_prefix(root).ok()).map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
                progress(ScanProgress { phase: "walk", done: files_seen, total: 0, label: dir, found: cands_seen + res.found });
            }
            let path = entry.path();
            let Some(ext) = ext_of(path) else { continue };
            if !systems::is_known_ext(&ext) {
                continue;
            }
            let Some(sys) = detect_system(root, path, &ext) else {
                // Folder isn't a TortOS system (DOS, PSP, Xbox…) and the
                // extension alone can't tell: leave it out.
                res.skipped_unknown += 1;
                continue;
            };
            // png is only a game on the PICO-8 shelf; elsewhere it's artwork.
            if !sys.exts.contains(&ext.as_str()) || (ext == "png" && sys.folder != "Pico-8") {
                continue;
            }
            if is_companion(path, &ext) {
                continue;
            }
            if ext == "m3u" && playlists::is_ours(&tx, path)? && !playlists::by_hand(&tx, path)? {
                ours.push(path.to_path_buf());
                continue;
            }
            let size = entry.metadata().map(|m| m.len() as i64).unwrap_or(0);
            cands_seen += 1;
            by_dir.entry(path.parent().unwrap().to_path_buf()).or_default().push(Cand {
                path: path.to_path_buf(),
                ext,
                sys,
                size,
            });
        }
        let mut groups: Vec<Vec<Cand>> = by_dir.into_values().map(dedupe_discs).collect();
        join_discs(&tx, root, &mut groups, &ours)?;
        let total: usize = groups.iter().map(|g| g.len()).sum();
        // Games whose file is gone or no longer the one to use: it may have another name now.
        let mut gone: HashMap<(PathBuf, String), i64> = {
            let chosen: HashSet<String> = groups.iter().flatten().map(|c| c.path.to_string_lossy().to_string()).collect();
            let left = existing.iter().filter(|(id, p)| !renamed.contains(id) && !seen.contains(p) && !chosen.contains(p));
            left.filter_map(|(id, p)| Some((name_key(Path::new(p))?, *id))).collect()
        };
        cands_seen = 0;
        let mut done = 0usize;
        for cands in groups {
            for c in cands {
                done += 1;
                let path = &c.path;
                let p = path.to_string_lossy().to_string();
                let file_name = path.file_name().unwrap().to_string_lossy().to_string();
                let stem = if c.ext.is_empty() { file_name.clone() } else { path.file_stem().unwrap().to_string_lossy().to_string() };
                if last_tick.elapsed().as_millis() >= 40 || done == total {
                    last_tick = std::time::Instant::now();
                    progress(ScanProgress { phase: "index", done, total, label: clean_title(&stem), found: res.found + 1 });
                }
                // What lies next to the discs of a playlist is the game's too.
                let discs = playlists::discs_of(path);
                let cover = find_cover(path).or_else(|| discs.iter().find_map(|d| find_cover(d))).map(|c| c.to_string_lossy().to_string());
                if cover.is_some() {
                    res.covers += 1;
                }
                let (title_id, encrypted) = match c.sys.folder {
                    crate::saves::N3DS => crate::titles::read(path).map_or((None, false), |t| (Some(t.id), t.encrypted)),
                    crate::saves::PSP => (crate::psp::read(path), false),
                    _ => (None, false),
                };
                // "Game.cue" replaced by "Game_mixed.cue" or "Game.chd" is the same game: keep its cover, rating, saves.
                let mut is_new = !known.contains(p.as_str());
                if is_new && !discs.is_empty() {
                    // The discs were games of their own until now: the playlist takes over what is known about them.
                    let before: Vec<&(i64, String)> = discs.iter().filter_map(|d| existing.iter().find(|(id, p)| Path::new(p) == d && !renamed.contains(id))).collect();
                    if let Some(((id, first), others)) = before.split_first() {
                        let others: Vec<i64> = others.iter().map(|o| o.0).collect();
                        crate::db::merge_games(&tx, *id, &others)?;
                        let old = Path::new(first).file_stem().map(|s| clean_title(&s.to_string_lossy())).unwrap_or_default();
                        tx.execute("UPDATE games SET path=?2, file_name=?3, title=CASE WHEN title=?4 THEN ?5 ELSE title END WHERE id=?1",
                            params![id, p, file_name, old, clean_title(&stem)])?;
                        renamed.extend(others);
                        renamed.insert(*id);
                        gone.retain(|_, g| !renamed.contains(g));
                        is_new = false;
                    }
                }
                if let Some(id) = name_key(path).filter(|_| is_new).and_then(|k| gone.remove(&k)) {
                    tx.execute("UPDATE games SET path=?2, file_name=?3 WHERE id=?1", params![id, p, file_name])?;
                    renamed.insert(id);
                    is_new = false;
                }
                let beside = |find: fn(&Path) -> Option<PathBuf>| find(path).or_else(|| discs.iter().find_map(|d| find(d))).map(|f| f.to_string_lossy().to_string());
                let (manual, walkthrough) = (beside(crate::manuals::find_existing), beside(crate::walkthroughs::find_existing));
                ins.execute(params![p, file_name, clean_title(&stem), c.sys.folder, c.size, cover, now, title_id, encrypted, manual, discs.len() as i64, walkthrough])?;
                if is_new {
                    res.added += 1;
                }
                seen.insert(p);
                res.found += 1;
            }
        }
        }
    }
    // Games that weren't found this time.
    let offline: Vec<&Path> = roots.iter().filter(|r| !r.is_dir()).map(|r| r.as_path()).collect();
    for (id, path) in &existing {
        if seen.contains(path) || renamed.contains(id) || offline.iter().any(|r| Path::new(path).starts_with(r)) {
            continue;
        }
        // Deleted, moved, its folder dropped from the library, or no longer counted
        // as a game (duplicate image, unknown system). Forget it unless the user
        // already put something into it; then keep it, marked missing.
        let removed = tx.execute(
            "DELETE FROM games WHERE id=?1 AND rating=0 AND status='not_played' AND notes=''
               AND id NOT IN (SELECT game_id FROM game_tags)
               AND id NOT IN (SELECT game_id FROM game_devices)
               AND id NOT IN (SELECT game_id FROM play_sessions WHERE game_id IS NOT NULL)
               AND id NOT IN (SELECT game_id FROM save_backups WHERE game_id IS NOT NULL)",
            [id],
        )?;
        if removed > 0 {
            res.removed += 1;
        } else {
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
    fn bin_goes_by_the_folder() {
        let root = Path::new("/roms");
        let of = |p: &str| detect_system(root, &root.join(p), "bin").map(|s| s.folder);
        assert_eq!(of("atari2600/Pitfall! (USA).bin"), Some("Atari 2600"));
        assert_eq!(of("Atari - 2600/P/Pitfall! (USA).bin"), Some("Atari 2600"));
        assert_eq!(of("Mega Drive/Sonic (USA).bin"), Some("Genesis"));
        assert_eq!(of("misc/Pitfall! (USA).bin"), None);
    }

    #[test]
    fn a_folder_inside_a_systems_folder_can_be_added_on_its_own() {
        let of = |root: &str, p: &str| {
            let file = Path::new(root).join(p);
            detect_system(Path::new(root), &file, &ext_of(&file).unwrap()).map(|s| s.folder)
        };
        assert_eq!(of("/games/SegaGenesis/new2", "Mortal Kombat II (W) [!].bin"), Some("Genesis"));
        assert_eq!(of("/games/SegaGenesis/new2", "Mortal Kombat II (E) (32X) [!].32x"), Some("Genesis"));
        assert_eq!(of("/games/SegaGenesis/new2", "misc/Hellfire (U) [!].bin"), Some("Genesis"));
        // What is inside the library folder, and an extension of one system, say more than the folders above.
        assert_eq!(of("/games/SegaGenesis/new2", "atari2600/Pitfall! (USA).bin"), Some("Atari 2600"));
        assert_eq!(of("/games/SegaGenesis/new2", "Metroid Fusion.gba"), Some("Game Boy Advance"));
        // The system above does not take such files.
        assert_eq!(of("/games/SegaGenesis/new2", "Game.iso"), None);
        assert_eq!(of("/games/new2", "Hellfire (U) [!].bin"), None);
    }

    #[test]
    fn titles() {
        assert_eq!(clean_title("Contra (USA) [!]"), "Contra");
        assert_eq!(clean_title("Final_Fantasy_VI (Japan) (Rev 1)"), "Final Fantasy VI");
        assert_eq!(clean_title("(prototype)"), "(prototype)");
        assert_eq!(clean_title("Road Rash (USA)_mixed"), "Road Rash");
        for s in ["_mixed", "_MIXED", " (mixed)", "_fixed", "_patched", " - Copy", "_track01", "_Track 1", " (Track 1)", "_v1.1", "_", "_patched_mixed"] {
            assert_eq!(strip_suffixes(&format!("Road Rash (USA){s}")), "Road Rash (USA)", "{s}");
        }
        for s in ["Road Rash (USA)", "NiGHTS into Dreams...", "Panzer Dragoon II", "Virtua Fighter 2", "Road Rash (USA) (Disc 1)", "Race Track 2", "_mixed", "__", "", "\u{e9}\u{e9}\u{e9}\u{e9}"] {
            assert_eq!(strip_suffixes(s), s);
        }
    }

    #[test]
    fn a_renamed_game_keeps_its_data() {
        let t = crate::testing::TempDir::new();
        let dir = t.path().join("Saturn/Alien Trilogy (USA)");
        fs::create_dir_all(&dir).unwrap();
        for f in ["Alien Trilogy (USA).cue", "Alien Trilogy (USA)_mixed.cue", "Croc (USA) (Disc 1).cue"] {
            fs::write(dir.join(f), b"x").unwrap();
        }
        let mut c = crate::db::open(Path::new(":memory:")).unwrap();
        let roots = [t.path().to_path_buf()];
        assert_eq!(scan(&mut c, &roots).unwrap().added, 2);
        c.execute("UPDATE games SET cover='c.png', scraped_at=1", []).unwrap();
        let id = |c: &Connection, f: &str| c.query_row("SELECT id FROM games WHERE file_name=?1", [f], |r| r.get::<_, i64>(0)).unwrap();
        let old = id(&c, "Alien Trilogy (USA).cue");

        fs::remove_file(dir.join("Alien Trilogy (USA).cue")).unwrap();
        fs::rename(dir.join("Croc (USA) (Disc 1).cue"), dir.join("Croc (USA) (Disc 2).cue")).unwrap();
        let r = scan(&mut c, &roots).unwrap();
        assert_eq!((r.found, r.added, r.removed, r.missing), (2, 1, 1, 0), "another disc is another game");
        assert_eq!(id(&c, "Alien Trilogy (USA)_mixed.cue"), old);
        let g = crate::db::list_games(&c).unwrap().into_iter().find(|g| g.id == old).unwrap();
        assert_eq!((g.cover.as_deref(), g.title.as_str(), g.missing), (Some("c.png"), "Alien Trilogy", false));

        // A one-file image that appears next to the tracks takes over the entry.
        let croc = id(&c, "Croc (USA) (Disc 2).cue");
        fs::write(dir.join("Croc (USA) (Disc 2)_mixed.bin"), b"x").unwrap();
        fs::write(dir.join("Croc (USA) (Disc 2)_mixed.cue"), b"FILE \"Croc (USA) (Disc 2)_mixed.bin\" BINARY").unwrap();
        let r = scan(&mut c, &roots).unwrap();
        assert_eq!((r.found, r.added, r.removed, r.missing), (2, 0, 0, 0));
        assert_eq!(id(&c, "Croc (USA) (Disc 2)_mixed.cue"), croc);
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
        // Redump Saturn: .cue + _mixed.cue over the same tracks -> one game.
        let sat = tmp.join("SegaSaturn/Redump - Sega Saturn/Daytona USA (USA)");
        fs::create_dir_all(&sat).unwrap();
        fs::write(sat.join("Daytona USA (USA).cue"), b"FILE \"Daytona USA (USA) (Track 01).bin\" BINARY").unwrap();
        fs::write(sat.join("Daytona USA (USA)_mixed.cue"), b"FILE \"Daytona USA (USA) (Track 01).bin\" BINARY").unwrap();
        fs::write(sat.join("Daytona USA (USA) (Track 01).bin"), b"x").unwrap();
        // CloneCD + cue of one disc -> one game.
        let tr = tmp.join("SegaSaturn/TruRip/Cyberia/Media (CD-ROM)");
        fs::create_dir_all(&tr).unwrap();
        fs::write(tr.join("Cyberia.ccd"), b"[CloneCD]").unwrap();
        fs::write(tr.join("Cyberia.img"), b"x").unwrap();
        fs::write(tr.join("Cyberia.cue"), b"FILE \"Cyberia.img\" BINARY").unwrap();
        // Multi-disc with a playlist -> just the .m3u.
        let ff = tmp.join("psx/FF8");
        fs::create_dir_all(&ff).unwrap();
        fs::write(ff.join("FF8.m3u"), b"FF8 (Disc 1).chd\nFF8 (Disc 2).chd\n").unwrap();
        fs::write(ff.join("FF8 (Disc 1).chd"), b"x").unwrap();
        fs::write(ff.join("FF8 (Disc 2).chd"), b"x").unwrap();
        // Folders that aren't TortOS systems are ignored.
        fs::create_dir_all(tmp.join("xbox/KOTOR")).unwrap();
        fs::write(tmp.join("xbox/Jade Empire.iso"), b"x").unwrap();
        fs::write(tmp.join("xbox/KOTOR/kotor.mds"), b"x").unwrap();
        fs::create_dir_all(tmp.join("PSP")).unwrap();
        fs::write(tmp.join("PSP/Moon.iso"), b"x").unwrap();
        fs::write(tmp.join("PSP/EBOOT.PBP"), b"x").unwrap();
        let mut c = crate::db::open(Path::new(":memory:")).unwrap();
        let r = scan(&mut c, &[tmp.clone()]).unwrap();
        assert_eq!(r.found, 7, "{r:?}");
        assert_eq!(r.added, 7);
        assert_eq!(r.skipped_unknown, 2);
        assert_eq!(r.covers, 1);
        let games = crate::db::list_games(&c).unwrap();
        let ct = games.iter().find(|g| g.title == "Chrono Trigger").unwrap();
        assert_eq!(ct.system.as_deref(), Some("SNES"));
        assert!(ct.cover.is_some());
        assert_eq!(games.iter().find(|g| g.file_name == "ff7.cue").unwrap().system.as_deref(), Some("PlayStation"));
        assert_eq!(games.iter().find(|g| g.title == "Metroid Fusion").unwrap().system.as_deref(), Some("Game Boy Advance"));
        let names: Vec<&str> = games.iter().map(|g| g.file_name.as_str()).collect();
        assert!(names.contains(&"Daytona USA (USA)_mixed.cue"), "{names:?}");
        assert!(names.contains(&"Cyberia.cue"), "{names:?}");
        assert!(names.contains(&"FF8.m3u"), "{names:?}");
        assert_eq!(games.iter().find(|g| g.file_name == "Cyberia.cue").unwrap().system.as_deref(), Some("Saturn"));
        // A deleted game the user rated stays, marked missing.
        let mf = games.iter().find(|g| g.title == "Metroid Fusion").unwrap().id;
        c.execute("UPDATE games SET rating=4 WHERE id=?1", [mf]).unwrap();
        fs::remove_file(tmp.join("misc/Metroid Fusion.gba")).unwrap();
        let r = scan(&mut c, &[tmp.clone()]).unwrap();
        assert_eq!((r.found, r.added, r.missing), (6, 0, 1));
        // An entry that is no longer a game but still on disk is forgotten, not "missing".
        c.execute("INSERT INTO games(path,file_name,title,system,added_at) VALUES(?1,'x','x','Saturn',0)",
            [tmp.join("SegaSaturn/TruRip/Cyberia/Media (CD-ROM)/Cyberia.ccd").to_string_lossy()]).unwrap();
        let r = scan(&mut c, &[tmp.clone()]).unwrap();
        assert_eq!((r.removed, r.missing), (1, 1));
        // Two roots: games from both.
        let other = std::env::temp_dir().join(format!("rl-scan2-{}", std::process::id()));
        let _ = fs::remove_dir_all(&other);
        fs::create_dir_all(other.join("gb")).unwrap();
        fs::write(other.join("gb/Tetris (World).gb"), b"x").unwrap();
        let both = [tmp.clone(), other.clone()];
        let r = scan(&mut c, &both).unwrap();
        assert_eq!((r.found, r.added), (7, 1));
        // An unplugged drive leaves its games alone.
        let away = other.with_extension("away");
        fs::rename(&other, &away).unwrap();
        let r = scan(&mut c, &both).unwrap();
        assert_eq!((r.found, r.removed, r.offline.len()), (6, 0, 1));
        assert!(crate::db::list_games(&c).unwrap().iter().any(|g| g.title == "Tetris"));
        fs::rename(&away, &other).unwrap();
        // Dropping a root forgets its untouched games.
        let r = scan(&mut c, &[tmp.clone()]).unwrap();
        assert_eq!(r.removed, 1);
        fs::remove_dir_all(&other).unwrap();
        fs::remove_dir_all(&tmp).unwrap();
    }
}
