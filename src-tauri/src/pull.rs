//! Games that are only on the console: which ones they are, and where on the PC they go.
//! Copying them is done in lib.rs.

use crate::{db, hare, playlists, saves, scan, scummvm, systems};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

type Res<T> = Result<T, String>;

/// How deep to look inside a system's folder: "Game/discs/Game 1.cue".
const DEPTH: usize = 3;
/// A .cue or .m3u is a few KB. Whatever is bigger is not one.
const SHEET_MAX: u64 = 1 << 20;

#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct RemoteFile {
    /// "SNES/Game.sfc", as the console spells it, without "roms/".
    pub path: String,
    pub size: u64,
    /// Unix seconds; 0 if the console does not say.
    #[serde(default)]
    pub mtime: u64,
    /// Which storage of the console it is on, counted as in its `space::Space`.
    #[serde(default)]
    pub volume: usize,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Found {
    /// Path of its main file under roms/; tells the games apart.
    pub path: String,
    pub title: String,
    pub file_name: String,
    pub system: String,
    pub discs: i64,
    pub size: u64,
    /// The file of a game on the PC that looks like the same one.
    pub like: Option<String>,
    /// A file it needs that is not on the console.
    pub lacks: Option<String>,
    /// All its files, the main one last.
    #[serde(skip)]
    pub files: Vec<RemoteFile>,
    /// How many folders at the start of its paths lead to the system's folder.
    #[serde(skip)]
    pub depth: usize,
}

/// What a look at the console is busy with.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    Folders,
    /// Sheets and playlists of the games that are only there.
    Sheets,
}

/// How far a look at the console is. Every folder (with the companion: system) and sheet is a question of its own, so a full card takes a while.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct LookedAt {
    pub step: Step,
    /// Folders or sheets that are done, and all of them. The total is 0 while the systems' own folders are looked at:
    /// they tell how many more there are.
    pub done: usize,
    pub total: usize,
    /// The system's folder being looked at.
    pub folder: String,
    /// Files seen so far.
    pub files: usize,
}

/// The library as far as it matters here.
pub struct Library {
    pub roots: Vec<PathBuf>,
    pub games: Vec<db::Game>,
}

impl Library {
    fn online(&self) -> impl Iterator<Item = &PathBuf> {
        self.roots.iter().filter(|r| r.is_dir())
    }

    /// Is its file there? Games of a drive that is not connected count as being there.
    fn on_pc(&self, g: &db::Game) -> bool {
        let p = Path::new(&g.path);
        p.exists() || (!g.missing && self.roots.iter().any(|r| p.starts_with(r) && !r.is_dir()))
    }

    /// The folder where the games of a system are, if it has any.
    pub fn system_dir(&self, system: &str) -> Option<PathBuf> {
        let mut dirs: BTreeMap<PathBuf, usize> = BTreeMap::new();
        for g in self.games.iter().filter(|g| g.system.as_deref() == Some(system) && !g.missing) {
            let p = Path::new(&g.path);
            let Some(root) = self.online().find(|r| p.starts_with(r)) else { continue };
            let own = p.ancestors().skip(1).take_while(|d| d.starts_with(root)).find(|d| is_dir_of(d, system));
            if let Some(d) = own {
                *dirs.entry(d.to_path_buf()).or_default() += 1;
            }
        }
        dirs.into_iter().max_by_key(|(_, n)| *n).map(|(d, _)| d)
    }

    /// Where each file of a game goes, in the order of `files`. A game whose file is gone from the PC goes back to its place.
    pub fn places(&self, f: &Found, root: &Path) -> Res<Vec<PathBuf>> {
        let parts = |p: &str| -> Vec<String> { p.split('/').map(String::from).collect() };
        let main = parts(&f.path);
        let back = self.games.iter().find(|g| {
            g.system.as_deref() == Some(&f.system) && g.file_name == f.file_name && self.online().any(|r| Path::new(&g.path).starts_with(r))
        });
        let mut cut = f.depth;
        let mut base = self.system_dir(&f.system).unwrap_or_else(|| root.join(&f.system));
        let own = &main[..main.len() - 1];
        if let Some(dir) = back.and_then(|g| Path::new(&g.path).parent()) {
            if f.files.iter().all(|x| parts(&x.path).starts_with(own)) {
                (cut, base) = (own.len(), dir.to_path_buf());
            }
        }
        f.files
            .iter()
            .map(|x| {
                let p = parts(&x.path);
                if p.len() <= cut || p[..cut] != main[..cut] || !p[cut..].iter().all(|c| safe(c)) {
                    return Err(format!("this name cannot be used on the PC: {}", x.path));
                }
                Ok(p[cut..].iter().fold(base.clone(), |d, c| d.join(c)))
            })
            .collect()
    }
}

fn is_dir_of(dir: &Path, system: &str) -> bool {
    dir.file_name().and_then(|n| systems::by_dir_name(&n.to_string_lossy())).is_some_and(|s| s.folder == system)
}

/// A name that stays inside its folder and that Windows can write.
fn safe(name: &str) -> bool {
    let device = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let numbered = |p: &str| device.strip_prefix(p).is_some_and(|n| n.len() == 1 && n.chars().all(|c| c.is_ascii_digit()));
    !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !name.chars().any(|c| c.is_control() || r#"\/:*?"<>|"#.contains(c))
        && !matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !numbered("COM")
        && !numbered("LPT")
}

/// Is it in the console's folder of ScummVM games? Any file is part of a game there.
fn is_scummvm(path: &str) -> bool {
    path.split('/').next().and_then(systems::by_dir_name).is_some_and(|s| s.folder == scummvm::FOLDER)
}

fn base_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn ext(path: &str) -> String {
    base_name(path).rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default()
}

/// Every file of the systems' folders on the console.
async fn walk(s: &hare::Session, seen: &impl Fn(LookedAt)) -> Res<Card> {
    let mut card = Card { files: Vec::new(), problems: Vec::new(), unread: Vec::new(), sheets: HashMap::new() };
    // The systems' own folders come first: after them it is known about how much there is to do.
    let mut dirs: VecDeque<(String, usize)> = s
        .list("roms")
        .await?
        .into_iter()
        .filter(|e| e.dir && safe(&e.name) && systems::by_dir_name(&e.name).is_some())
        .map(|e| (e.name, 0))
        .collect();
    let mut done = 0;
    let systems = dirs.len();
    let mut whole = true;
    while let Some((dir, depth)) = dirs.pop_front() {
        let at = |done, total| seen(LookedAt { step: Step::Folders, done, total, folder: dir.split('/').next().unwrap_or(&dir).into(), files: card.files.len() });
        if whole {
            // Whether it can do that shows with the first one.
            let done = systems - 1 - dirs.len();
            at(done, if done == 0 { 0 } else { systems });
            if let Some(t) = s.tree(&dir).await {
                card.take(t);
                continue;
            }
            // Then folder by folder, this one and the rest.
            whole = false;
        }
        at(done, if depth == 0 { 0 } else { done + 1 + dirs.len() });
        done += usize::from(depth > 0);
        let entries = match s.list(&format!("roms/{dir}")).await {
            Ok(l) => l,
            // Gone since, or more files than TortOS can list. If the console itself is gone, so are the rest.
            Err(e) if s.check().await == hare::Health::Ok => {
                card.problems.push(format!("{dir}: {e}"));
                if !e.contains("not found") {
                    card.unread.push((dir, e));
                }
                continue;
            }
            Err(e) => return Err(e),
        };
        for e in entries.into_iter().filter(|e| !e.name.starts_with('.')) {
            let path = format!("{dir}/{}", e.name);
            if !safe(&e.name) {
                card.problems.push(format!("{path}: this name cannot be used on the PC"));
            } else if !e.dir {
                card.files.push(RemoteFile { path, size: e.size, mtime: e.mtime, volume: 0 });
            } else if depth < DEPTH {
                dirs.push_back((path, depth + 1));
            }
        }
    }
    Ok(card)
}

impl Card {
    /// Sheets and playlists among these files whose text is not known yet.
    fn not_read<'a>(&self, files: &'a [RemoteFile]) -> Vec<&'a RemoteFile> {
        files.iter().filter(|f| !is_scummvm(&f.path) && matches!(ext(&f.path).as_str(), "cue" | "gdi" | "m3u") && f.size <= SHEET_MAX && !self.sheets.contains_key(&f.path)).collect()
    }

    pub async fn look(s: &hare::Session, seen: impl Fn(LookedAt)) -> Res<Card> {
        walk(s, &seen).await
    }

    fn take(&mut self, t: hare::Tree) {
        for u in t.unread {
            self.problems.push(format!("{}: {}", u.path, u.why));
            self.unread.push((u.path, u.why));
        }
        for f in t.files {
            if !f.path.split('/').all(safe) {
                self.problems.push(format!("{}: this name cannot be used on the PC", f.path));
            } else if !f.path.split('/').any(|n| n.starts_with('.')) {
                self.files.push(RemoteFile { path: f.path, size: f.size, mtime: f.mtime, volume: f.volume });
            }
        }
    }

    /// Takes over the text of sheets that did not change since an earlier look.
    pub fn keep_sheets(&mut self, old: Card) {
        let same: HashSet<&RemoteFile> = old.files.iter().filter(|f| f.mtime != 0).collect();
        for f in self.files.iter().filter(|f| same.contains(f)) {
            if let Some(text) = old.sheets.get(&f.path) {
                self.sheets.entry(f.path.clone()).or_insert_with(|| text.clone());
            }
        }
    }

    /// The folders of ScummVM games, and of what is around them, as "Indy" or "LucasArts/Indy", with their files as
    /// ("ATLANTIS/ATLANTIS.000", size).
    pub fn scummvm_dirs(&self) -> Res<BTreeMap<String, Vec<(String, u64)>>> {
        if let Some((_, e)) = self.unread.iter().find(|(d, _)| d.split('/').next() == Some(scummvm::FOLDER)) {
            return Err(e.clone());
        }
        let mut out: BTreeMap<String, Vec<(String, u64)>> = BTreeMap::new();
        for f in &self.files {
            let Some(rel) = f.path.strip_prefix(scummvm::FOLDER).and_then(|r| r.strip_prefix('/')) else { continue };
            for (i, _) in rel.match_indices('/').take(2) {
                out.entry(rel[..i].to_string()).or_default().push((rel[i + 1..].to_string(), f.size));
            }
        }
        Ok(out)
    }

    /// Files in a system's folder and in the folders inside it, as ("Game/", "Game.cue"). An error if some
    /// could not be read: then nobody knows which games are not there.
    pub fn games_in(&self, folder: &str) -> Res<Vec<(String, String)>> {
        let inside = |p: &str| p == folder || p.strip_prefix(folder).is_some_and(|r| r.starts_with('/') && r.matches('/').count() == 1);
        if let Some((_, e)) = self.unread.iter().find(|(d, _)| inside(d)) {
            return Err(e.clone());
        }
        let split = |f: &RemoteFile| {
            let rel = f.path.strip_prefix(folder)?.strip_prefix('/')?;
            let (dir, name) = rel.split_at(rel.rfind('/').map_or(0, |i| i + 1));
            (dir.matches('/').count() < 2).then(|| (dir.to_string(), name.to_string()))
        };
        Ok(self.files.iter().filter_map(split).collect())
    }
}

/// Leaves out the games the PC has, with their tracks and discs.
fn without_known(files: Vec<RemoteFile>, lib: &Library) -> Vec<RemoteFile> {
    // System -> file name of a game or of one of its discs -> names of the files that go with it.
    let mut known: HashMap<&str, HashMap<String, HashSet<String>>> = HashMap::new();
    let mut folders: HashSet<String> = HashSet::new();
    for g in lib.games.iter().filter(|g| lib.on_pc(g)) {
        let Some(system) = g.system.as_deref() else { continue };
        let main = PathBuf::from(&g.path);
        if system == scummvm::FOLDER && !main.is_file() {
            folders.insert(g.file_name.to_lowercase());
            continue;
        }
        for file in playlists::discs_of(&main).into_iter().chain([main]) {
            let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            let parts = crate::companion_files(&file).iter().map(|p| name(p)).collect::<Vec<_>>();
            known.entry(system).or_default().entry(name(&file)).or_default().extend(parts);
        }
    }
    let of = |f: &RemoteFile| known.get(systems::by_dir_name(f.path.split('/').next()?)?.folder);
    let dir = |f: &RemoteFile| f.path[..f.path.len() - base_name(&f.path).len()].to_string();
    let mut parts: HashMap<String, HashSet<&String>> = HashMap::new();
    for f in &files {
        if let Some(p) = of(f).and_then(|k| k.get(&base_name(&f.path).to_lowercase())) {
            parts.entry(dir(f)).or_default().extend(p);
        }
    }
    let is_known = |f: &RemoteFile| {
        if is_scummvm(&f.path) {
            // The game's folder, or the one of a shelf above it ("LucasArts/Indy").
            return f.path.rsplit_once('/').is_some_and(|(dirs, _)| dirs.split('/').skip(1).take(2).any(|d| folders.contains(&d.to_lowercase())));
        }
        let name = base_name(&f.path).to_lowercase();
        // Tracks can lie in a folder below their sheet.
        let above = f.path.match_indices('/').map(|(i, _)| &f.path[..=i]);
        of(f).is_some_and(|k| k.contains_key(&name)) || above.into_iter().any(|d| parts.get(d).is_some_and(|p| p.contains(&name)))
    };
    let gone: Vec<bool> = files.iter().map(is_known).collect();
    files.into_iter().zip(gone).filter(|(_, g)| !g).map(|(f, _)| f).collect()
}

/// A folder for a moment.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Res<Scratch> {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("retro-library-look-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Makes games of the files the way the library would once it had them: the scan runs over empty
/// files with the same names. Only the sheets have their text.
fn games_of(files: &[RemoteFile], sheets: &HashMap<String, Vec<u8>>) -> Res<Vec<Found>> {
    let scratch = Scratch::new()?;
    let root = scratch.0.as_path();
    let io = |e: std::io::Error| e.to_string();
    for f in files {
        let e = ext(&f.path);
        if is_scummvm(&f.path) || systems::is_known_ext(&e) || matches!(e.as_str(), "sub" | "mdf") {
            let p = root.join(&f.path);
            std::fs::create_dir_all(p.parent().unwrap_or(root)).map_err(io)?;
            std::fs::write(&p, sheets.get(&f.path).map_or(&[][..], |b| b)).map_err(io)?;
        }
    }
    let mut conn = db::open(Path::new(":memory:")).map_err(|e| e.to_string())?;
    scan::scan(&mut conn, &[root.to_path_buf()]).map_err(|e| e.to_string())?;

    let there: HashMap<String, &RemoteFile> = files.iter().map(|f| (f.path.to_lowercase(), f)).collect();
    let rel = |p: &Path| -> String {
        let p = playlists::tidy(p);
        let p = p.strip_prefix(root).unwrap_or(&p);
        p.components().filter_map(|c| if let Component::Normal(c) = c { Some(c.to_string_lossy()) } else { None }).collect::<Vec<_>>().join("/")
    };
    let mut out = Vec::new();
    for g in db::list_games(&conn).map_err(|e| e.to_string())? {
        let Some(system) = g.system else { continue };
        let main = Path::new(&g.path);
        let path = rel(main);
        let (mut all, mut lacks) = (Vec::<RemoteFile>::new(), None);
        for p in crate::needed_files(main) {
            let p = rel(&p);
            match there.get(&p.to_lowercase()) {
                Some(f) if !all.contains(f) => all.push((*f).clone()),
                Some(_) => {}
                None => lacks = lacks.or(Some(p)),
            }
        }
        // A playlist the scan made up is not on the console. The scan of the library makes it again.
        all.extend(there.get(&path.to_lowercase()).map(|f| (*f).clone()));
        let dirs: Vec<&str> = path.split('/').collect();
        let depth = (1..dirs.len()).rev().find(|n| is_dir_of(Path::new(dirs[n - 1]), &system)).unwrap_or(1);
        out.push(Found { size: all.iter().map(|f| f.size).sum(), path, title: g.title, file_name: g.file_name, system, discs: g.discs, like: None, lacks, files: all, depth });
    }
    Ok(out)
}

/// What a game is called apart from the region, version and extension.
fn plain(file_name: &str) -> String {
    scan::clean_title(saves::stem(file_name)).chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// What was on the console's card at the last look.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Card {
    pub files: Vec<RemoteFile>,
    /// What could not be read.
    pub problems: Vec<String>,
    /// Folders that are there but did not open, and why.
    unread: Vec<(String, String)>,
    /// Text of the sheets and playlists that were needed so far.
    sheets: HashMap<String, Vec<u8>>,
}

/// The games on the console that the PC does not have. With the `card` of an earlier look only the library is
/// looked at again, and the console is asked for no more than sheets not read yet.
pub async fn look(s: &hare::Session, lib: Library, card: Option<Card>, seen: impl Fn(LookedAt)) -> Res<(Vec<Found>, Card)> {
    let mut card = match card {
        Some(c) => c,
        None => walk(s, &seen).await?,
    };
    let all = card.files.clone();
    let (files, lib) = tauri::async_runtime::spawn_blocking(move || (without_known(all, &lib), lib)).await.map_err(|e| e.to_string())?;
    let to_read = card.not_read(&files);
    for (done, f) in to_read.iter().enumerate() {
        let folder = f.path.split('/').next().unwrap_or_default().to_string();
        seen(LookedAt { step: Step::Sheets, done, total: to_read.len(), folder, files: files.len() });
        if let Some(b) = s.download(&format!("roms/{}", f.path)).await? {
            card.sheets.insert(f.path.clone(), b);
        }
    }
    let sheets = card.sheets.clone();
    let found = tauri::async_runtime::spawn_blocking(move || compare(&files, &sheets, &lib)).await.map_err(|e| e.to_string())??;
    Ok((found, card))
}

/// The same from an earlier look alone, without asking the console. None if it would have to be asked for a sheet.
pub fn look_back(lib: &Library, card: &Card) -> Res<Option<Vec<Found>>> {
    let files = without_known(card.files.clone(), lib);
    if !card.not_read(&files).is_empty() {
        return Ok(None);
    }
    compare(&files, &card.sheets, lib).map(Some)
}

fn compare(files: &[RemoteFile], sheets: &HashMap<String, Vec<u8>>, lib: &Library) -> Res<Vec<Found>> {
    let mut found = games_of(files, sheets)?;
    let mut here: HashMap<(&str, String), &str> = HashMap::new();
    for g in lib.games.iter().filter(|g| lib.on_pc(g)) {
        here.insert((g.system.as_deref().unwrap_or(""), plain(&g.file_name)), &g.file_name);
    }
    for f in &mut found {
        f.like = here.get(&(f.system.as_str(), plain(&f.file_name))).map(|n| n.to_string());
    }
    // The same file twice on the console (or on its SD card too) is one game.
    let mut seen = HashSet::new();
    found.sort_by_key(|f| (f.system.clone(), f.title.to_lowercase(), f.lacks.is_some(), f.path.clone()));
    found.retain(|f| seen.insert((f.system.clone(), f.file_name.to_lowercase())));
    Ok(found)
}

/// The covers on the console. A folder is listed only once, so that no picture is asked for that is not there:
/// for hundreds of games that would be minutes.
#[derive(Default)]
pub struct Pictures(HashMap<String, Option<HashSet<String>>>);

impl Pictures {
    /// Where the cover of this game is, best first.
    pub async fn of(&mut self, s: &hare::Session, f: &Found) -> Vec<String> {
        let mut out = Vec::new();
        for place in cover_places(f) {
            let (dir, name) = place.rsplit_once('/').unwrap_or(("", &place));
            if !self.0.contains_key(dir) {
                let there = match s.list(&format!("roms/{dir}")).await {
                    Ok(l) => Some(l.into_iter().map(|e| e.name.to_lowercase()).collect()),
                    Err(e) if e.contains("not found") => Some(HashSet::new()),
                    // Too many files to list, say.
                    Err(_) => None,
                };
                self.0.insert(dir.to_string(), there);
            }
            if self.0[dir].as_ref().is_none_or(|l| l.contains(&name.to_lowercase())) {
                out.push(place);
            }
        }
        out
    }
}

/// Pictures a cover can be in on the console, best first.
fn cover_places(f: &Found) -> Vec<String> {
    let (dir, file) = f.path.rsplit_once('/').unwrap_or(("", &f.path));
    let system = f.path.split('/').take(f.depth).collect::<Vec<_>>().join("/");
    let stem = if f.system == scummvm::FOLDER { file } else { saves::stem(file) };
    let mut out = vec![format!("{dir}/.media/{stem}.png")];
    if dir != system {
        // TortOS names the cover after the game's own folder.
        out.push(format!("{system}/.media/{}.png", base_name(dir)));
        out.push(format!("{system}/.media/{stem}.png"));
    }
    out.extend(["Imgs", "images"].map(|d| format!("{system}/{d}/{stem}.png")));
    out
}

/// Free space where this folder is or will be. None if the system does not say.
pub fn free_space(dir: &Path) -> Option<u64> {
    free_at(dir.ancestors().find(|d| d.is_dir())?)
}

#[cfg(windows)]
fn free_at(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(dir: *const u16, free: *mut u64, total: *mut u64, all_free: *mut u64) -> i32;
    }
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0;
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(free)
}

#[cfg(unix)]
#[allow(clippy::unnecessary_cast)] // the types differ between Linux and macOS
fn free_at(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(c.as_ptr(), &mut st) } == 0).then(|| st.f_bavail as u64 * st.f_frsize as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_stay_inside() {
        for ok in ["Game (USA).sfc", "Pok\u{e9}mon.gb", "Comix Zone.md", "COM10.bin", "Dr. Mario.nes"] {
            assert!(safe(ok), "{ok}");
        }
        for bad in ["", ".", "..", "a\\b", "C:x", "a/b", "what?.sfc", "x.", "x ", "NUL", "com1.gb", "a\nb"] {
            assert!(!safe(bad), "{bad:?}");
        }
    }

    #[test]
    fn tells_the_free_space() {
        let t = crate::testing::TempDir::new();
        assert!(free_space(&t.path().join("not/there/yet")).unwrap() > 0);
    }
}
