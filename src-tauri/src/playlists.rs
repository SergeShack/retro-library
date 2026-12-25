//! Games on several discs: finding the discs that belong together by their names, and the .m3u
//! playlists made for them, so that the library and the console have one game instead of several.

use crate::scan;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

/// Images an .m3u can list.
const IMAGES: &[&str] = &["chd", "cue", "gdi", "cdi", "ccd", "mds", "pbp", "iso", "img", "toc"];

/// "Game (USA) (Disc 1 of 2) (Arcade)" taken apart.
#[derive(Debug, PartialEq, Clone)]
struct DiscName {
    /// "Game (USA)". Empty for "Disc 1".
    before: String,
    /// "(Arcade)"
    after: String,
    /// What goes between the two in the name of the whole game.
    sep: char,
    number: u32,
    total: Option<u32>,
}

fn is_sep(c: char) -> bool {
    matches!(c, ' ' | '_' | '-' | '.')
}

/// "1", "1 of 2" or, with letters allowed, "A": (number, total, what is left).
fn disc_number(s: &str, letters: bool) -> Option<(u32, Option<u32>, &str)> {
    let digits = |s: &str| s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let n = digits(s);
    if n == 0 {
        let c = s.chars().next().filter(|c| letters && c.is_ascii_alphabetic())?.to_ascii_lowercase();
        return (c <= 'h').then(|| (c as u32 - 'a' as u32 + 1, None, &s[1..]));
    }
    if n > 2 {
        return None;
    }
    let (number, rest) = (s[..n].parse().ok()?, &s[n..]);
    let of = rest.trim_start_matches(is_sep);
    if of.get(..2).is_some_and(|w| w.eq_ignore_ascii_case("of")) {
        let t = of[2..].trim_start_matches(is_sep);
        let n = digits(t);
        if (1..=2).contains(&n) {
            return Some((number, t[..n].parse().ok(), &t[n..]));
        }
    }
    Some((number, None, rest))
}

fn disc_name(stem: &str) -> Option<DiscName> {
    let s = scan::strip_suffixes(stem);
    let low = s.to_ascii_lowercase();
    for (at, _) in low.char_indices() {
        let Some(word) = ["disc", "disk", "cd"].into_iter().find(|w| low[at..].starts_with(w)) else { continue };
        let prev = s[..at].chars().next_back();
        let close = match prev {
            Some('(') => Some(')'),
            Some('[') => Some(']'),
            None => None,
            Some(c) if is_sep(c) => None,
            Some(_) => continue, // "(2CD)", "ACD1"
        };
        let tail = &s[at + word.len()..];
        let value = tail.trim_start_matches(is_sep);
        // "Disc A" only in brackets, and never "(CDA)".
        let Some((number, total, rest)) = disc_number(value, close.is_some() && value.len() < tail.len()) else { continue };
        let (start, after) = match close {
            Some(c) => match rest.strip_prefix(c) {
                Some(after) => (at - 1, after),
                None => continue,
            },
            None if rest.is_empty() || rest.starts_with(|c: char| is_sep(c) || c == '(' || c == '[') => (at, rest),
            None => continue,
        };
        return Some(DiscName {
            before: s[..start].trim_end_matches([' ', '_', '-']).trim_end_matches(if close.is_none() { '.' } else { ' ' }).to_string(),
            after: after.trim_matches(is_sep).to_string(),
            sep: prev.filter(|c| close.is_none() && matches!(c, '_' | '.')).unwrap_or(' '),
            number,
            total,
        });
    }
    None
}

/// The folder a game's playlist goes to: that of the disc, or the one above if every disc has its
/// own ("Game (Disc 1)/Game (Disc 1).cue").
fn home<'a>(root: &Path, file: &'a Path, number: u32) -> Option<&'a Path> {
    let dir = file.parent()?;
    let own = dir != root && dir.file_name().and_then(|n| disc_name(n.to_str()?)).is_some_and(|d| d.number == number);
    if own { dir.parent() } else { Some(dir) }
}

/// A playlist to be: its discs are positions in the list `find` was given.
#[derive(Debug, PartialEq)]
pub struct Playlist {
    pub path: PathBuf,
    pub text: String,
    pub discs: Vec<usize>,
}

/// Complete sets of discs among the images of one library folder, given as (file, system).
/// An incomplete set, or two copies of a disc that cannot be told apart, stay separate.
pub fn find(root: &Path, images: &[(&Path, &str)]) -> Vec<Playlist> {
    let mut sets: BTreeMap<(PathBuf, &str, String), Vec<(DiscName, usize)>> = BTreeMap::new();
    for (i, (file, system)) in images.iter().enumerate() {
        let ext = file.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !IMAGES.contains(&ext.as_str()) {
            continue;
        }
        let Some(d) = file.file_stem().and_then(|s| disc_name(s.to_str()?)).filter(|d| !d.before.is_empty()) else { continue };
        let Some(dir) = home(root, file, d.number) else { continue };
        sets.entry((dir.to_path_buf(), system, d.before.to_lowercase())).or_default().push((d, i));
    }
    let mut out = Vec::new();
    for ((dir, _, _), discs) in sets {
        let mut numbers: Vec<u32> = discs.iter().map(|d| d.0.number).collect();
        numbers.sort();
        numbers.dedup();
        let versions = if numbers.len() == discs.len() {
            vec![discs] // what follows may differ: "(Disc 1) (Arcade Mode)", "(Disc 2) (Simulation Mode)"
        } else {
            let mut by_after: BTreeMap<String, Vec<(DiscName, usize)>> = BTreeMap::new();
            for d in discs {
                by_after.entry(d.0.after.to_lowercase()).or_default().push(d);
            }
            by_after.into_values().collect()
        };
        out.extend(versions.into_iter().filter_map(|v| playlist(&dir, v, images)));
    }
    out
}

fn playlist(dir: &Path, mut discs: Vec<(DiscName, usize)>, images: &[(&Path, &str)]) -> Option<Playlist> {
    discs.sort_by_key(|d| d.0.number);
    let first = discs[0].0.clone();
    let in_a_row = discs.iter().enumerate().all(|(i, d)| d.0.number == first.number + i as u32);
    let last = discs.last()?.0.number;
    if discs.len() < 2 || first.number > 1 || !in_a_row || discs.iter().any(|d| d.0.total.is_some_and(|t| t > last)) {
        return None;
    }
    let same_after = discs.iter().all(|d| d.0.after.eq_ignore_ascii_case(&first.after));
    let name = if same_after && !first.after.is_empty() { format!("{}{}{}", first.before, first.sep, first.after) } else { first.before };
    let lines: Option<Vec<String>> = discs.iter().map(|(_, i)| line(dir, images[*i].0)).collect();
    let text = lines?.into_iter().map(|l| l + "\n").collect();
    Some(Playlist { path: dir.join(format!("{name}.m3u")), text, discs: discs.into_iter().map(|d| d.1).collect() })
}

/// A disc as a playlist in `dir` names it.
fn line(dir: &Path, disc: &Path) -> Option<String> {
    let parts: Option<Vec<&str>> = disc.strip_prefix(dir).ok()?.components().map(|c| c.as_os_str().to_str()).collect();
    Some(parts?.join("/")).filter(|l| !l.starts_with('#'))
}

/// The discs of an .m3u, as full paths. Empty for anything else.
pub fn discs_of(file: &Path) -> Vec<PathBuf> {
    if !file.extension().is_some_and(|e| e.eq_ignore_ascii_case("m3u")) {
        return vec![];
    }
    let dir = file.parent().unwrap_or(Path::new(""));
    scan::referenced(file).iter().map(|l| tidy(&dir.join(l.replace('\\', "/")))).collect()
}

/// Without "." and "..".
pub fn tidy(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

// ---------- which playlists are the app's own ----------

/// Did the app make this playlist, and has nobody changed it since?
pub fn is_ours(conn: &Connection, path: &Path) -> rusqlite::Result<bool> {
    let made: Option<String> = conn.query_row("SELECT text FROM playlists WHERE path=?1", [path.to_string_lossy()], |r| r.get(0)).optional()?;
    Ok(made.is_some_and(|text| std::fs::read(path).is_ok_and(|b| b == text.as_bytes())))
}

/// Writes a playlist unless it is there already. Never over one the app did not make.
pub fn write(conn: &Connection, path: &Path, text: &str) -> Result<(), String> {
    let err = |e: rusqlite::Error| e.to_string();
    if path.exists() && !is_ours(conn, path).map_err(err)? {
        return Err("there is another playlist with this name".into());
    }
    if !std::fs::read(path).is_ok_and(|b| b == text.as_bytes()) {
        std::fs::write(path, text).map_err(|e| e.to_string())?;
    }
    conn.execute("INSERT INTO playlists(path, text) VALUES(?1,?2) ON CONFLICT(path) DO UPDATE SET text=excluded.text", params![path.to_string_lossy(), text]).map_err(err)?;
    Ok(())
}

/// Takes away a playlist of the app's own whose discs are no longer a set.
pub fn remove(conn: &Connection, path: &Path) -> rusqlite::Result<()> {
    if is_ours(conn, path)? {
        let _ = std::fs::remove_file(path);
    }
    conn.execute("DELETE FROM playlists WHERE path=?1", [path.to_string_lossy()])?;
    Ok(())
}

/// A disc got another file ("Game (Disc 1)_mixed.cue"): puts it in the playlist.
pub fn replace_disc(conn: &Connection, playlist: &Path, old: &Path, new: &Path) -> Result<(), String> {
    let dir = playlist.parent().unwrap_or(Path::new(""));
    let discs = discs_of(playlist);
    let lines: Option<Vec<String>> = discs.iter().map(|d| line(dir, if d == old { new } else { d })).collect();
    let text: String = lines.ok_or("the playlist could not be changed")?.into_iter().map(|l| l + "\n").collect();
    write(conn, playlist, &text)
}

// ---------- discs put together by the user ----------

/// Was this playlist made of discs the user chose?
pub fn by_hand(conn: &Connection, path: &Path) -> rusqlite::Result<bool> {
    conn.query_row("SELECT EXISTS(SELECT 1 FROM playlists WHERE path=?1 AND by_hand)", [path.to_string_lossy()], |r| r.get(0))
}

/// Size of a game with all files that belong to it.
pub fn size_with_files(file: &Path) -> i64 {
    crate::companion_files(file).iter().filter_map(|f| f.metadata().ok()).map(|m| m.len() as i64).sum()
}

/// The innermost folder all files are in.
fn common_dir(files: &[PathBuf]) -> Option<PathBuf> {
    files[0].ancestors().skip(1).find(|d| files.iter().all(|f| f.starts_with(d))).map(Path::to_path_buf)
}

/// Makes one game of discs whose names do not tell that they belong together. `ids` are in the
/// order of the discs; the first one becomes the whole game and takes over what the others have.
pub fn combine(conn: &mut Connection, roots: &[PathBuf], ids: &[i64], name: &str) -> Result<(), String> {
    let err = |e: rusqlite::Error| e.to_string();
    let name = name.trim();
    if name.is_empty() || name.ends_with('.') || name.contains(|c: char| c.is_control() || "\\/:*?\"<>|".contains(c)) {
        return Err("The name cannot be empty, end with a dot or contain \\ / : * ? \" < > |".into());
    }
    let games = ids.iter().map(|id| crate::db::get_game(conn, *id)).collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
    if games.len() < 2 {
        return Err("Select at least two discs".into());
    }
    if games.iter().any(|g| g.system != games[0].system) {
        return Err("The discs are of different systems".into());
    }
    let files: Vec<PathBuf> = games.iter().map(|g| PathBuf::from(&g.path)).collect();
    for f in &files {
        let ext = f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let name = f.file_name().unwrap_or_default().to_string_lossy();
        if !IMAGES.contains(&ext.as_str()) {
            return Err(format!("{name} is not a disc image"));
        }
        if !f.is_file() {
            return Err(format!("{name} was not found"));
        }
    }
    // A scan has to find the playlist, and see the same system in it.
    let system = |file: &Path, ext: &str| roots.iter().filter(|r| file.starts_with(r)).find_map(|r| scan::detect_system(r, file, ext));
    let ext = files[0].extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let sys = system(&files[0], &ext).filter(|s| s.exts.contains(&"m3u")).ok_or("Games of this system cannot be on several discs")?;
    let path = common_dir(&files).map(|d| d.join(format!("{name}.m3u"))).filter(|p| system(p, "m3u").is_some_and(|s| s.folder == sys.folder));
    let path = path.ok_or("The discs are too far apart. Put them into one folder and scan again.")?;
    if path.exists() {
        return Err(format!("{name}.m3u is there already, choose another name"));
    }
    let lines: Option<Vec<String>> = files.iter().map(|f| line(path.parent()?, f)).collect();
    let text: String = lines.ok_or("A file name cannot be put into a playlist")?.into_iter().map(|l| l + "\n").collect();

    let tx = conn.transaction().map_err(err)?;
    write(&tx, &path, &text)?;
    let store = || -> rusqlite::Result<()> {
        tx.execute("UPDATE playlists SET by_hand=1 WHERE path=?1", [path.to_string_lossy()])?;
        crate::db::merge_games(&tx, ids[0], &ids[1..])?;
        let title = Some(scan::clean_title(name)).filter(|t| !t.is_empty()).unwrap_or_else(|| name.to_string());
        tx.execute("UPDATE games SET path=?2, file_name=?3, title=?4, size=?5, discs=?6 WHERE id=?1",
            params![ids[0], path.to_string_lossy(), format!("{name}.m3u"), title, size_with_files(&path), files.len() as i64])?;
        Ok(())
    };
    store().and_then(|_| tx.commit()).map_err(|e| {
        let _ = std::fs::remove_file(&path);
        e.to_string()
    })
}

/// Undoes `combine`. What is known about the game stays with the first disc.
pub fn split(conn: &mut Connection, id: i64) -> Result<(), String> {
    let err = |e: rusqlite::Error| e.to_string();
    let g = crate::db::get_game(conn, id).map_err(err)?;
    let list = PathBuf::from(&g.path);
    if !by_hand(conn, &list).map_err(err)? {
        return Err("Only games you put together yourself can be split".into());
    }
    if !is_ours(conn, &list).map_err(err)? {
        return Err(format!("{} was changed outside the app. Delete it yourself and scan again.", g.file_name));
    }
    let discs = discs_of(&list);
    let tx = conn.transaction().map_err(err)?;
    for (i, d) in discs.iter().enumerate() {
        let file = d.file_name().unwrap_or_default().to_string_lossy();
        let title = scan::clean_title(&d.file_stem().unwrap_or_default().to_string_lossy());
        let (path, size) = (d.to_string_lossy(), size_with_files(d));
        if i == 0 {
            tx.execute("UPDATE games SET path=?2, file_name=?3, title=?4, size=?5, discs=0 WHERE id=?1", params![id, path, file, title, size]).map_err(err)?;
        } else {
            tx.execute("INSERT INTO games(path, file_name, title, system, size, added_at) VALUES(?1,?2,?3,?4,?5,?6)",
                params![path, file, title, g.system, size, crate::db::now()]).map_err(err)?;
        }
    }
    tx.execute("DELETE FROM playlists WHERE path=?1", [&g.path]).map_err(err)?;
    std::fs::remove_file(&list).map_err(|e| format!("{} could not be deleted: {e}", g.file_name))?;
    tx.commit().map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(s: &str) -> Option<(String, u32, Option<u32>, String)> {
        disc_name(s).map(|d| (d.before, d.number, d.total, d.after))
    }

    #[test]
    fn disc_names() {
        for (name, before, number, total, after) in [
            ("Final Fantasy VII (Europe) (Disc 1)", "Final Fantasy VII (Europe)", 1, None, ""),
            ("Deep Fear (USA) (Disc 2) (Unl)_mixed", "Deep Fear (USA)", 2, None, "(Unl)"),
            ("Command & Conquer (GB) - (Disc 1 of 2) [GDI]", "Command & Conquer (GB)", 1, Some(2), "[GDI]"),
            ("Metal Gear Solid (CD2)", "Metal Gear Solid", 2, None, ""),
            ("Grandia disc 1", "Grandia", 1, None, ""),
            ("mgs_cd1", "mgs", 1, None, ""),
            ("Parasite.Eve.CD2.Russian.Paradox", "Parasite.Eve", 2, None, "Russian.Paradox"),
            ("Game [Disk B]", "Game", 2, None, ""),
            ("Sonic CD (Disc 1)", "Sonic CD", 1, None, ""),
            ("Disc 1", "", 1, None, ""),
            ("\u{e9}t\u{e9} (Disc 1)", "\u{e9}t\u{e9}", 1, None, ""),
        ] {
            assert_eq!(parts(name), Some((before.into(), number, total, after.into())), "{name}");
        }
        for name in ["Sonic CD", "Parasite Eve [2CD] [SLUS-00662]", "Discworld 2", "Game (Disc)", "Game CD100", "Game (CDA)", "Abcd1", "Game Disc A", ""] {
            assert_eq!(parts(name), None, "{name}");
        }
    }

    fn found(files: &[&str]) -> Vec<(String, String)> {
        let paths: Vec<PathBuf> = files.iter().map(|f| Path::new("/r").join(f)).collect();
        let images: Vec<(&Path, &str)> = paths.iter().map(|p| (p.as_path(), "PlayStation")).collect();
        find(Path::new("/r"), &images).into_iter().map(|p| (p.path.strip_prefix("/r").unwrap().to_string_lossy().replace('\\', "/"), p.text)).collect()
    }
    fn one(path: &str, text: &str) -> Vec<(String, String)> {
        vec![(path.into(), text.into())]
    }

    #[test]
    fn sets_of_discs() {
        assert_eq!(found(&["psx/G (Disc 2).chd", "psx/G (Disc 1).chd", "psx/Other.chd"]), one("psx/G.m3u", "G (Disc 1).chd\nG (Disc 2).chd\n"));
        // A folder per disc: the playlist goes next to the folders.
        assert_eq!(
            found(&["ss/D (USA) (Disc 1) (Unl)/D (USA) (Disc 1) (Unl)_mixed.cue", "ss/D (USA) (Disc 2) (Unl)/D (USA) (Disc 2) (Unl).cue"]),
            one("ss/D (USA) (Unl).m3u", "D (USA) (Disc 1) (Unl)/D (USA) (Disc 1) (Unl)_mixed.cue\nD (USA) (Disc 2) (Unl)/D (USA) (Disc 2) (Unl).cue\n")
        );
        assert_eq!(found(&["G/g_disc_1/G disc 1.cue", "G/g_disc_2/G disc 2.cue"]), one("G/G.m3u", "g_disc_1/G disc 1.cue\ng_disc_2/G disc 2.cue\n"));
        // From disc 0, dots, different ends.
        assert_eq!(found(&["Z (Disc 0).cue", "Z (Disc 1).cue"]).len(), 1);
        assert_eq!(found(&["P.E.CD1.Rus.cue", "P.E.CD2.Rus.cue"])[0].0, "P.E.Rus.m3u");
        assert_eq!(found(&["T (USA) (Disc 1) (Arcade).cue", "T (USA) (Disc 2) (Sim).cue"])[0].0, "T (USA).m3u");
        // Two versions of one game.
        let two = found(&["G (Disc 1).cue", "G (Disc 2).cue", "G (Disc 1) (Rev 1).cue", "G (Disc 2) (Rev 1).cue"]);
        assert_eq!(two.iter().map(|p| p.0.as_str()).collect::<Vec<_>>(), ["G.m3u", "G (Rev 1).m3u"]);
        // Not whole, not discs, or not to be told apart.
        for alone in [
            &["G (Disc 1).cue"][..],
            &["G (Disc 2).cue", "G (Disc 3).cue"],
            &["G (Disc 1).cue", "G (Disc 3).cue"],
            &["G (Disc 1 of 3).cue", "G (Disc 2 of 3).cue"],
            &["G (Disc 1).zip", "G (Disc 2).zip"],
            &["a/G (Disc 1).cue", "b/G (Disc 2).cue"],
            &["Disc 1.cue", "Disc 2.cue"],
        ] {
            assert_eq!(found(alone), [], "{alone:?}");
        }
    }
}
