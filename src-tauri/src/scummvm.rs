//! ScummVM games. Everywhere else a game is a file; here it is a folder with all that is in it,
//! and the path of the game in the library is that of the folder.

use crate::{saves, systems};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const FOLDER: &str = "ScummVM";
/// libretro's name for it, for covers and info.
pub const CATALOG: &str = "ScummVM";

/// Folders of a collection that hold no games ("ScummVM/LucasArts/Indy") are looked into this deep.
const SHELVES: usize = 3;
const JUNK: &[&str] = &["thumbs.db", "desktop.ini", ".ds_store"];
/// A folder with nothing but these has an installer or a disc image, which ScummVM cannot run.
const NO_DATA: &[&str] = &[
    "exe", "msi", "iso", "zip", "rar", "7z", "txt", "pdf", "nfo", "url", "htm", "html", "jpg", "jpeg", "png", "ico", "md5", "sfv", "diz", "torrent",
];

/// Everything in the folder of a game as ("MANIAC/00.LFL", its path), sorted.
pub fn files_of(game: &Path) -> Vec<(String, PathBuf)> {
    let mut all = saves::walk(game);
    all.retain(|(rel, _)| {
        let name = rel.rsplit('/').next().unwrap_or(rel).to_lowercase();
        !JUNK.contains(&name.as_str()) && !name.ends_with(".download")
    });
    all
}

/// Is this a folder of ScummVM games: "ScummVM" itself?
pub fn holds_games(dir: &Path) -> bool {
    dir.file_name().and_then(|n| systems::by_dir_name(&n.to_string_lossy())).is_some_and(|s| s.folder == FOLDER)
}

/// The games in a folder of ScummVM games. `skip` tells the folders that have pictures or manuals.
pub fn games_in(shelf: &Path, skip: &dyn Fn(&str) -> bool) -> Vec<PathBuf> {
    fn dirs(d: &Path, skip: &dyn Fn(&str) -> bool) -> (Vec<PathBuf>, bool) {
        let all: Vec<_> = std::fs::read_dir(d).into_iter().flatten().flatten().collect();
        let files = all.iter().any(|e| {
            let n = e.file_name().to_string_lossy().to_lowercase();
            e.path().is_file() && !n.starts_with('.') && !JUNK.contains(&n.as_str())
        });
        let mut dirs: Vec<PathBuf> = all.iter().map(|e| e.path()).filter(|p| p.is_dir()).filter(|p| {
            let n = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            !n.starts_with('.') && !skip(&n)
        }).collect();
        dirs.sort();
        (dirs, files)
    }
    fn go(d: &Path, depth: usize, skip: &dyn Fn(&str) -> bool, out: &mut Vec<PathBuf>) {
        for dir in dirs(d, skip).0 {
            // Any folder may belong to a game, so nothing is skipped by its name here.
            let (inside, files) = dirs(&dir, &|_| false);
            let is_disc = |p: &PathBuf| {
                let n = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
                ["cd", "disc", "disk"].iter().any(|w| n.strip_prefix(w).is_some_and(|r| r.trim_start_matches([' ', '_', '-']).chars().all(|c| c.is_ascii_digit())))
            };
            // Several folders and no file: other games are in them, unless they are the discs of one.
            if !files && inside.len() > 1 && !inside.iter().all(is_disc) && depth < SHELVES {
                go(&dir, depth + 1, skip, out);
            } else if has_data(&dir) {
                out.push(dir);
            }
        }
    }
    let mut out = Vec::new();
    go(shelf, 1, skip, &mut out);
    out
}

fn has_data(dir: &Path) -> bool {
    let files = files_of(dir);
    // An installer is setup.exe with its archives: setup_game-1.bin of GOG, Data-A.bin, data1.cab.
    let installer = files.iter().map(|(rel, _)| rel.to_lowercase()).any(|f| !f.contains('/') && f.starts_with("setup") && f.ends_with(".exe"));
    files.iter().any(|(rel, _)| {
        let name = rel.rsplit('/').next().unwrap_or(rel).to_lowercase();
        let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
        !NO_DATA.contains(&ext) && !(installer && matches!(ext, "bin" | "cab" | "inf"))
    })
}

/// What ScummVM may call this game ("tentacle", "scumm:tentacle"), surest first: what a .scummvm file in it says,
/// the name of LucasArts' numbered data files, the name of the folder.
pub fn ids_of(game: &Path) -> Vec<String> {
    let files = files_of(game);
    let ext = |rel: &str| rel.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    for (_, p) in files.iter().filter(|(rel, _)| matches!(ext(rel).as_str(), "scummvm" | "svm")) {
        if p.metadata().is_ok_and(|m| m.len() < 1024) {
            let id = std::fs::read_to_string(p).ok().and_then(|t| t.lines().next().map(|l| l.trim().to_lowercase())).unwrap_or_default();
            let short = id.split_once(':').map(|(_, i)| i.to_string());
            out.push(id);
            out.extend(short);
        }
    }
    let mut data: Vec<&String> = files.iter().map(|(rel, _)| rel).filter(|rel| matches!(ext(rel).as_str(), "000" | "la0")).collect();
    // The game itself before another one inside it.
    data.sort_by_key(|rel| rel.matches('/').count());
    // SCUMM is the engine of those, and libretro names it when another engine has a game with that id too.
    out.extend(data.iter().filter_map(|rel| Some(rel.rsplit('/').next()?.rsplit_once('.')?.0.to_lowercase())).flat_map(|i| [format!("scumm:{i}"), i]));
    out.extend(game.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    out.retain(|i| !i.is_empty());
    let mut seen = std::collections::HashSet::new();
    out.retain(|i| seen.insert(i.clone()));
    out
}

/// Which game each save is of, given as (file name of the game, its ids). ScummVM calls saves after the entry in its
/// list: "tentacle.s01", or "tentacle-1.s01" for a second copy. The longest id wins; two copies of a game share theirs.
pub fn group<'a>(all: &[saves::Remote], games: &[(&'a str, Vec<String>)]) -> (HashMap<&'a str, Vec<saves::Remote>>, Vec<saves::Remote>) {
    let mut by: HashMap<&str, Vec<saves::Remote>> = HashMap::new();
    let mut other = Vec::new();
    for r in all {
        let name = r.path.rsplit('/').next().unwrap_or("").to_lowercase();
        let entry = saves::stem(&name);
        let fits = |id: &str| !id.is_empty() && entry.strip_prefix(id).is_some_and(|rest| rest.is_empty() || rest.starts_with('-'));
        let best = |ids: &[String]| ids.iter().map(|i| i.rsplit(':').next().unwrap_or(i)).filter(|i| fits(i)).map(str::len).max();
        let longest = games.iter().filter_map(|g| best(&g.1)).max();
        if longest.is_none() || !r.path.starts_with("saves/ScummVM/") {
            other.push(r.clone());
            continue;
        }
        for (game, _) in games.iter().filter(|g| best(&g.1) == longest) {
            by.entry(game).or_default().push(r.clone());
        }
    }
    (by, other)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;

    #[test]
    fn whose_save_it_is() {
        let r = |n: &str| saves::Remote { path: format!("saves/ScummVM/{n}"), size: 1, mtime: 0 };
        let ids = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let games = [("DOTT", ids(&["scumm:tentacle", "tentacle", "dott"])), ("Sky", ids(&["sky"])), ("MI", ids(&["monkey"])), ("MI2", ids(&["monkey2"]))];
        let (by, other) = group(&["tentacle.s00", "tentacle-1.s03", "SKY-VM.000", "monkey2.s01", "monkey-vga.s01", "tentacles.s01", "loom.s01"].map(r), &games);
        assert_eq!((by["DOTT"].len(), by["Sky"].len(), by["MI"].len(), by["MI2"].len(), other.len()), (2, 1, 1, 1, 2));
    }

    #[test]
    fn a_game_is_a_folder() {
        let t = TempDir::new();
        for f in ["DOTT/TENTACLE.000", "DOTT/MANIAC/00.LFL", "indy4cd/README", "indy4cd/ATLANTIS/ATLANTIS.000", "LucasArts/Loom/000.LFL", "LucasArts/Dig/DIG.LA0",
            "Two Discs/CD1/A.DAT", "Two Discs/CD2/B.DAT", "Wrapped/GAME/X.DAT", "Remastered/setup_dott.exe", "Remastered/setup_dott-1.bin", "Remastered/readme.txt",
            "Repack/setup.exe", "Repack/Redist/dxwebsetup.exe", "Repack/Data-A.bin", "Repack/autorun.inf", "Old CD/SETUP.EXE", "Old CD/GAME.DAT",
            "Imgs/DOTT.png", "Disc.iso", ".media/x.dat"] {
            t.put(&format!("ScummVMgames/{f}"), "x");
        }
        let shelf = t.path().join("ScummVMgames");
        assert!(holds_games(&shelf) && !holds_games(&shelf.join("DOTT")));
        let games: Vec<String> = games_in(&shelf, &|n| n == "imgs").iter().map(|g| g.strip_prefix(&shelf).unwrap().to_string_lossy().replace('\\', "/")).collect();
        assert_eq!(games, ["DOTT", "LucasArts/Dig", "LucasArts/Loom", "Old CD", "Two Discs", "Wrapped", "indy4cd"]);
        assert_eq!(ids_of(&shelf.join("DOTT")), ["scumm:tentacle", "tentacle", "dott"]);
        assert_eq!(ids_of(&shelf.join("indy4cd")), ["scumm:atlantis", "atlantis", "indy4cd"]);
        t.put("ScummVMgames/DOTT/x.scummvm", "sci:kq6\n");
        assert_eq!(ids_of(&shelf.join("DOTT"))[..2], ["sci:kq6", "kq6"]);
    }
}
