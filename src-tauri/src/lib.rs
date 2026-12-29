mod applog;
mod db;
mod ccd;
mod discs;
mod hare;
mod instance;
mod manuals;
mod nearby;
mod page_window;
mod playlists;
mod pull;
mod saves;
mod scan;
mod scrape;
mod scummvm;
mod serials;
mod space;
mod stats;
mod transfer;
mod psp;
mod recycle;
mod report;
mod systems;
mod titles;
mod updates;
mod walkthroughs;
#[cfg(test)]
mod e2e;
#[cfg(test)]
mod testing;

use serde::Serialize;
use applog::log;
use space::Space;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, Runtime, State};

pub struct AppState {
    db: Mutex<rusqlite::Connection>,
    data_dir: PathBuf,
    /// Connected TortOS console: (device id, session).
    console: tokio::sync::Mutex<Option<(i64, hare::Session)>>,
    /// Set to stop the running conversion of disc images.
    stop_join: std::sync::Arc<AtomicBool>,
    /// What `console_only` found last, on this device.
    only_there: Mutex<(i64, Vec<pull::Found>)>,
    last_look: Mutex<LastLook>,
    /// Set to stop the running download of games.
    stop_download: AtomicBool,
    /// What `check_update` found last.
    update: Mutex<Option<updates::Update>>,
}

impl AppState {
    fn open(data_dir: PathBuf) -> rusqlite::Result<Self> {
        let db = Mutex::new(db::open(&data_dir.join("library.db"))?);
        Ok(AppState { db, data_dir, console: tokio::sync::Mutex::new(None), stop_join: Default::default(), only_there: Default::default(), last_look: Default::default(), stop_download: Default::default(), update: Default::default() })
    }
}

type Res<T> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn pick_data_dir(app: &AppHandle) -> Res<PathBuf> {
    // On a Mac that would be inside the app, and go with it when a new version replaces it.
    let exe = if cfg!(target_os = "macos") { None } else { std::env::current_exe().ok() };
    instance::data_dir(std::env::var_os(instance::DATA_DIR_VAR).map(PathBuf::from), exe.as_deref().and_then(Path::parent), || {
        app.path().app_data_dir().unwrap_or_else(|_| PathBuf::from("RetroLibraryData"))
    })
}

// ---------- library ----------

#[derive(Serialize)]
struct AppInfo {
    version: String,
    data_dir: String,
    systems: Vec<systems::System>,
    statuses: Vec<&'static str>,
}

#[tauri::command]
fn app_info(app: AppHandle, state: State<AppState>) -> AppInfo {
    AppInfo {
        version: app.package_info().version.to_string(),
        data_dir: state.data_dir.to_string_lossy().to_string(),
        systems: systems::SYSTEMS.to_vec(),
        statuses: db::STATUSES.to_vec(),
    }
}

/// The newest version on GitHub when it is newer than this one.
#[tauri::command]
async fn check_update(app: AppHandle, state: State<'_, AppState>) -> Res<Option<updates::UpdateView>> {
    let Some(source) = updates::Source::new()? else { return Ok(None) };
    let found = source.check(&app.package_info().version).await?;
    let view = found.as_ref().map(updates::Update::view);
    *state.update.lock().unwrap() = found;
    Ok(view)
}

#[derive(Serialize, Clone)]
struct UpdateProgress {
    done: u64,
    total: u64,
}

/// Installs what `check_update` found, starts it and closes this one.
#[tauri::command]
async fn install_update(app: AppHandle, state: State<'_, AppState>) -> Res<()> {
    let update = state.update.lock().unwrap().clone().ok_or("There is no new version")?;
    let source = updates::Source::new()?.ok_or("There is no new version")?;
    let place = updates::this_app()?;
    log!("updating {} to {}", place.display(), update.version);
    source
        .install(&update, &place, |done, total| {
            let _ = app.emit("update-progress", UpdateProgress { done, total });
        })
        .await
        .inspect_err(|e| log!("update failed: {e}"))?;
    log!("updated to {}, starting it", update.version);
    updates::start(&place)?;
    app.exit(0);
    Ok(())
}

#[tauri::command]
fn get_settings(state: State<AppState>) -> Res<HashMap<String, String>> {
    db::all_settings(&state.db.lock().unwrap()).map_err(err)
}

#[tauri::command]
fn set_setting(state: State<AppState>, key: String, value: String) -> Res<()> {
    db::set_setting(&state.db.lock().unwrap(), &key, &value).map_err(err)
}

#[tauri::command]
async fn scan_library<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>) -> Res<scan::ScanResult> {
    let roots: Vec<PathBuf> =
        db::list_roots(&state.db.lock().unwrap()).map_err(err)?.into_iter().map(PathBuf::from).collect();
    if roots.is_empty() {
        return Err("Add a games folder first".into());
    }
    // Scanning touches the disk a lot; keep it off the UI thread.
    let path = state.data_dir.join("library.db");
    tauri::async_runtime::spawn_blocking(move || {
        let mut conn = db::open(&path).map_err(err)?;
        let r = scan::scan_with(&mut conn, &roots, &mut |p| {
            let _ = app.emit("scan-progress", p);
        });
        match &r {
            Ok(r) => log!("scan of {roots:?}: {} games, {} new, {} missing, {} removed, offline {:?}", r.found, r.added, r.missing, r.removed, r.offline),
            Err(e) => log!("scan FAILED: {e}"),
        }
        r.map_err(err)
    })
    .await
    .map_err(err)?
}

/// Makes one game of discs the user chose, in this order.
#[tauri::command]
fn combine_discs(state: State<AppState>, ids: Vec<i64>, name: String) -> Res<()> {
    let mut conn = state.db.lock().unwrap();
    let roots: Vec<PathBuf> = db::list_roots(&conn).map_err(err)?.into_iter().map(PathBuf::from).collect();
    let r = playlists::combine(&mut conn, &roots, &ids, &name);
    log!("combining {} discs into {name:?}: {r:?}", ids.len());
    r
}

#[tauri::command]
fn split_discs(state: State<AppState>, id: i64) -> Res<()> {
    let r = playlists::split(&mut state.db.lock().unwrap(), id);
    log!("splitting game {id} into discs: {r:?}");
    r
}

#[tauri::command]
fn list_roots(state: State<AppState>) -> Res<Vec<String>> {
    db::list_roots(&state.db.lock().unwrap()).map_err(err)
}

#[tauri::command]
fn add_root(state: State<AppState>, path: String) -> Res<Vec<String>> {
    let conn = state.db.lock().unwrap();
    db::add_root(&conn, &path).map_err(err)?;
    db::list_roots(&conn).map_err(err)
}

#[tauri::command]
fn remove_root(state: State<AppState>, path: String) -> Res<Vec<String>> {
    let conn = state.db.lock().unwrap();
    db::remove_root(&conn, &path).map_err(err)?;
    db::list_roots(&conn).map_err(err)
}

#[tauri::command]
fn list_devices(state: State<AppState>) -> Res<Vec<db::Device>> {
    db::list_devices(&state.db.lock().unwrap()).map_err(err)
}

#[tauri::command]
fn save_device(state: State<AppState>, device: db::Device) -> Res<db::Device> {
    let conn = state.db.lock().unwrap();
    let id = db::save_device(&conn, &device)?;
    db::get_device(&conn, id).map_err(err)
}

#[tauri::command]
async fn delete_device(state: State<'_, AppState>, id: i64) -> Res<()> {
    let mut c = state.console.lock().await;
    if c.as_ref().map(|(d, _)| *d == id).unwrap_or(false) {
        *c = None;
    }
    db::delete_device(&state.db.lock().unwrap(), id).map_err(err)?;
    // The next device can get the same number.
    let _ = std::fs::remove_file(card_file(&state, id));
    Ok(())
}

#[tauri::command]
fn set_on_device(state: State<AppState>, ids: Vec<i64>, device: i64, on: bool) -> Res<()> {
    db::set_on_device(&mut state.db.lock().unwrap(), &ids, device, on).map_err(err)
}

#[tauri::command]
fn list_games(state: State<AppState>) -> Res<Vec<db::Game>> {
    db::list_games(&state.db.lock().unwrap()).map_err(err)
}

#[tauri::command]
fn update_game(state: State<AppState>, id: i64, patch: db::GamePatch) -> Res<db::Game> {
    let conn = state.db.lock().unwrap();
    db::update_game(&conn, id, &patch)?;
    db::get_game(&conn, id).map_err(err)
}

#[tauri::command]
fn set_game_tags(state: State<AppState>, id: i64, tags: Vec<String>) -> Res<db::Game> {
    let mut conn = state.db.lock().unwrap();
    db::set_game_tags(&mut conn, id, &tags).map_err(err)?;
    db::get_game(&conn, id).map_err(err)
}

#[tauri::command]
fn list_tags(state: State<AppState>) -> Res<Vec<(String, i64)>> {
    db::list_tags(&state.db.lock().unwrap()).map_err(err)
}

/// Copies the chosen picture into the data folder (empty `src` removes the cover).
#[tauri::command]
fn set_cover(state: State<AppState>, id: i64, src: String) -> Res<db::Game> {
    let conn = state.db.lock().unwrap();
    let value: Option<String> = if src.is_empty() {
        None
    } else {
        let src = PathBuf::from(src);
        let ext = src.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_else(|| "png".into());
        let dir = state.data_dir.join("covers");
        std::fs::create_dir_all(&dir).map_err(err)?;
        // New name each time so the webview doesn't show a cached picture.
        let dst = dir.join(format!("{id}-{}.{ext}", db::now()));
        std::fs::copy(&src, &dst).map_err(err)?;
        Some(dst.to_string_lossy().to_string())
    };
    conn.execute("UPDATE games SET cover=?1 WHERE id=?2", rusqlite::params![value, id]).map_err(err)?;
    db::get_game(&conn, id).map_err(err)
}

// ---------- console (TortOS Over The Hare) ----------

#[derive(Serialize)]
struct ConsoleInfo {
    device: db::Device,
    base: String,
    rom_folders: Vec<String>,
}

/// Connects to a TortOS console. `device_id` 0 creates a new console entry named `name`.
#[tauri::command]
async fn console_connect(
    state: State<'_, AppState>,
    device_id: i64,
    name: String,
    host: String,
    usb_host: String,
    pin: String,
) -> Res<ConsoleInfo> {
    let usb = if !host.trim().is_empty() && nearby::unplugged(&usb_host) { "" } else { usb_host.as_str() };
    let s = hare::Session::connect_either(usb, &host, &pin).await?;
    let os = if s.is_companion().await? { "android" } else { "tortos" };
    let rom_folders = s.list("roms").await?.into_iter().filter(|e| e.dir).map(|e| e.name).collect();
    let volumes = s.space().await;
    let device = {
        let conn = state.db.lock().unwrap();
        let mut d = if device_id == 0 {
            let name = if !name.trim().is_empty() { name } else if os == "android" { "Android".into() } else { "TortOS".into() };
            db::Device { id: 0, name, kind: "tortos".into(), host: String::new(), usb_host: String::new(), os: os.into(), space: None }
        } else {
            let chosen = db::get_device(&conn, device_id).map_err(err)?;
            let right = db::entry_for(&db::list_devices(&conn).map_err(err)?, &chosen, &host, os).inspect_err(|e| log!("not connected to {}: {e}", s.base))?;
            db::get_device(&conn, right).map_err(err)?
        };
        d.host = host.trim().to_string();
        // Only TortOS has a cable address: another entry keeps its own.
        if d.id == device_id || device_id == 0 {
            d.usb_host = usb_host.trim().to_string();
        }
        d.kind = "tortos".into();
        d.os = os.into();
        let id = db::save_device(&conn, &d)?;
        if let Some(volumes) = volumes {
            let used = d.space.map(|s| s.used).unwrap_or_default();
            db::set_space(&conn, id, &Space { at: db::now(), volumes, used }).map_err(err)?;
        }
        db::get_device(&conn, id).map_err(err)?
    };
    let base = s.base.clone();
    log!("connected to {base} (device {}, {os}{})", device.id, if device_id != 0 && device.id != device_id { format!("; {device_id} was chosen") } else { String::new() });
    forget_card(&state);
    *state.console.lock().await = Some((device.id, s));
    Ok(ConsoleInfo { device, base, rom_folders })
}

#[tauri::command]
async fn console_disconnect(state: State<'_, AppState>) -> Res<()> {
    log!("disconnected");
    *state.console.lock().await = None;
    Ok(())
}

async fn session(state: &State<'_, AppState>) -> Res<(i64, hare::Session)> {
    state.console.lock().await.clone().ok_or_else(|| "Console is not connected".to_string())
}

/// Asks the console whether the connection is still good. The page does this every few seconds.
#[tauri::command]
async fn console_check(state: State<'_, AppState>) -> Res<hare::Health> {
    let (_, s) = session(&state).await?;
    let h = s.check().await;
    if h == hare::Health::Denied {
        log!("{} no longer accepts this session: it was started again with a new PIN", s.base);
    }
    Ok(h)
}

/// Opens the page of the connected console in a window of the app, already signed in.
/// False when it has none, like the Android companion.
#[tauri::command]
async fn open_console_page(app: AppHandle, state: State<'_, AppState>) -> Res<bool> {
    let (id, s) = session(&state).await?;
    if !nearby::has_page(&s.base).await? {
        return Ok(false);
    }
    let name = db::get_device(&state.db.lock().unwrap(), id).map_err(err)?.name;
    page_window::open(&app, &s, &name)?;
    log!("opened the page of {}", s.base);
    Ok(true)
}

/// Consoles whose page can be opened in the browser now. See nearby.rs for which come first.
#[tauri::command]
async fn find_consoles(state: State<'_, AppState>) -> Res<nearby::Nearby> {
    let devices = db::list_devices(&state.db.lock().unwrap()).map_err(err)?;
    let saved = devices
        .into_iter()
        .filter(|d| d.kind == "tortos" && !d.host.trim().is_empty())
        .map(|d| nearby::Place { name: d.name, host: d.host })
        .collect();
    let found = nearby::find(nearby::on_cable(), saved).await?;
    log!("looked for consoles: USB cable {}, pages {:?}", found.cable, found.pages.iter().map(|p| &p.url).collect::<Vec<_>>());
    Ok(found)
}

#[derive(Serialize, Default, Debug)]
struct OnConsole {
    found: usize,
    /// Library games with only some of their files there.
    incomplete: Vec<String>,
    /// Games with all their discs there, but not the playlist that makes them one game.
    loose: Vec<String>,
    /// Games there that the library does not have under that name.
    unknown: Vec<String>,
}

/// Files next to games that are not games themselves.
const NOT_GAMES: [&str; 19] = [
    "bin", "img", "sub", "ccd", "mdf", "raw", "txt", "xml", "db", "png", "jpg", "jpeg", "srm", "sav", "cfg", "dat", "json", "nfo", "old",
];

/// Files in a system's folder on the console and in the folders inside it, as ("Game/", "Game.cue").
/// Games copied by hand often have a folder of their own.
async fn games_in(s: &hare::Session, folder: &str) -> Res<Vec<(String, String)>> {
    let mut out = Vec::new();
    let mut dirs = vec![String::new()];
    while let Some(dir) = dirs.pop() {
        let entries = match s.list(format!("roms/{folder}/{dir}").trim_end_matches('/')).await {
            Ok(entries) => entries,
            Err(e) if e.contains("not found") => continue,
            Err(e) => return Err(e),
        };
        for e in entries.into_iter().filter(|e| !e.name.starts_with('.')) {
            if !e.dir {
                out.push((dir.clone(), e.name));
            } else if dir.is_empty() {
                dirs.push(format!("{}/", e.name));
            }
        }
    }
    Ok(out)
}

/// Which ScummVM games are there: folders, not files. Extras may be missing (a .PIF, a readme): a game counts as
/// incomplete only without a real part of its data.
fn scummvm_there(dirs: &BTreeMap<String, Vec<(String, u64)>>, games: &[db::Game], there: &mut Vec<i64>, r: &mut OnConsole) {
    let mut known: Vec<&String> = Vec::new();
    for g in games {
        // At the top before one on a shelf.
        let same = |d: &&String| d.rsplit('/').next().is_some_and(|n| n.eq_ignore_ascii_case(&g.file_name));
        let Some(dir) = dirs.keys().filter(same).min_by_key(|d| d.contains('/')) else { continue };
        known.push(dir);
        let on: HashMap<String, u64> = dirs[dir].iter().map(|(f, size)| (f.to_lowercase(), *size)).collect();
        let (mut all, mut lacks) = (0, 0);
        for (rel, p) in scummvm::files_of(Path::new(&g.path)) {
            let size = p.metadata().map_or(0, |m| m.len());
            all += size;
            if on.get(&rel.to_lowercase()) != Some(&size) {
                lacks += size;
            }
        }
        if lacks * 100 > all {
            r.incomplete.push(g.title.clone());
        } else {
            there.push(g.id);
        }
    }
    let top = dirs.keys().filter(|d| !d.contains('/'));
    r.unknown.extend(top.filter(|d| !known.iter().any(|k| k == d || k.starts_with(&format!("{d}/")))).map(|d| format!("{}/{d}", scummvm::FOLDER)));
}

/// Syncs which library games are on the connected console's card.
#[tauri::command]
async fn console_refresh<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>) -> Res<OnConsole> {
    let (device, s) = session(&state).await?;
    let mut games: BTreeMap<String, Vec<db::Game>> = BTreeMap::new();
    for g in db::list_games(&state.db.lock().unwrap()).map_err(err)? {
        if let Some(f) = g.system.clone().filter(|f| f != "Android") {
            games.entry(f).or_default().push(g);
        }
    }
    let mut r = OnConsole::default();
    let mut there: Vec<i64> = Vec::new();
    let changes = forget_card(&state);
    let started = std::time::Instant::now();
    let mut card = pull::Card::look(&s, |at| {
        let _ = app.emit("console-progress", at);
    })
    .await?;
    log!("looked at the console's card in {:.1} s", started.elapsed().as_secs_f32());
    if let Some(old) = saved_card(&state, device) {
        card.keep_sheets(old.card);
    }
    if let Some(games) = games.remove(scummvm::FOLDER) {
        scummvm_there(&card.scummvm_dirs()?, &games, &mut there, &mut r);
    }
    for (folder, games) in &games {
        let mut files = card.games_in(folder)?;
        // Playlists first: the discs they list are not games of their own.
        files.sort_by_key(|(dir, f)| (!dir.is_empty(), !f.to_lowercase().ends_with(".m3u")));
        let parts_of = |g: &db::Game| -> Vec<String> {
            companion_files(Path::new(&g.path)).iter().filter_map(|p| Some(p.file_name()?.to_string_lossy().to_string())).collect()
        };
        let mut known: Vec<String> = Vec::new();
        // The library may have the same file twice: then it is the copy that was sent or marked before.
        let mut on: Vec<&db::Game> = Vec::new();
        for (_, name) in &files {
            if known.contains(name) {
                continue;
            }
            let same = games.iter().filter(|g| g.file_name == *name);
            if let Some(g) = same.max_by_key(|g| (g.devices.contains(&device), g.last_sent_at, !g.missing, -g.id)) {
                known.push(name.clone());
                known.extend(parts_of(g));
                on.push(g);
            }
        }
        there.extend(on.iter().map(|g| g.id));
        let rest: Vec<&(String, String)> = files.iter().filter(|(_, f)| !known.contains(f)).collect();
        let off: Vec<&db::Game> = games.iter().filter(|g| !on.iter().any(|o| o.file_name == g.file_name)).collect();
        if !rest.is_empty() {
            for g in &off {
                if parts_of(g).iter().any(|n| rest.iter().any(|(_, f)| f == n)) {
                    // All its discs are there, sent by themselves before they were one game. It counts as
                    // being there, so that it can be deleted.
                    let discs = playlists::discs_of(Path::new(&g.path));
                    let has = |d: &PathBuf| d.file_name().is_some_and(|n| rest.iter().any(|(_, f)| *f == n.to_string_lossy()));
                    let all_discs = !discs.is_empty() && discs.iter().all(has);
                    if all_discs {
                        there.push(g.id);
                    }
                    // The tracks count too.
                    let whole = all_discs && needed_files(Path::new(&g.path)).iter().all(has);
                    if whole { &mut r.loose } else { &mut r.incomplete }.push(g.title.clone());
                }
            }
        }
        let same = |f: &str| scan::strip_suffixes(saves::stem(f)).to_lowercase();
        for (dir, f) in rest {
            let ext = f.rsplit('.').next().unwrap_or("").to_lowercase();
            if !NOT_GAMES.contains(&ext.as_str()) {
                let ours = off.iter().find(|g| same(&g.file_name) == same(f));
                r.unknown.push(format!("{folder}/{dir}{f}{}", ours.map(|g| format!(" (here it is {})", g.file_name)).unwrap_or_default()));
            }
        }
    }
    let volumes = s.space().await;
    let mut conn = state.db.lock().unwrap();
    if let Some(volumes) = volumes {
        db::set_space(&conn, device, &Space { at: db::now(), volumes, used: space::used(&card) }).map_err(err)?;
    }
    let tx = conn.transaction().map_err(err)?;
    tx.execute(
        "DELETE FROM game_devices WHERE device_id=?1 AND game_id NOT IN (SELECT id FROM games WHERE system='Android')",
        [device],
    )
    .map_err(err)?;
    for id in there {
        r.found += tx.execute("INSERT OR IGNORE INTO game_devices(game_id, device_id) VALUES(?1,?2)", [id, device]).map_err(err)?;
    }
    tx.commit().map_err(err)?;
    log!("on the console: {} library games; incomplete: {:?}; discs without a playlist: {:?}; not in the library: {:?}", r.found, r.incomplete, r.loose, r.unknown);
    keep_card(&state, changes, device, card);
    Ok(r)
}

#[derive(serde::Serialize)]
struct ConsoleApp {
    #[serde(flatten)]
    app: hare::App,
    in_library: bool,
}

/// Installed Android apps on the connected handheld (companion only).
#[tauri::command]
async fn console_apps(state: State<'_, AppState>) -> Res<Vec<ConsoleApp>> {
    let (_, s) = session(&state).await?;
    let apps = s.apps().await?.ok_or("This console has no Android apps (it is not running the companion)")?;
    let conn = state.db.lock().unwrap();
    let mut st = conn.prepare("SELECT 1 FROM games WHERE path=?1").map_err(err)?;
    Ok(apps
        .into_iter()
        .map(|a| {
            let in_library = st.exists([format!("android://{}", a.package)]).unwrap_or(false);
            ConsoleApp { app: a, in_library }
        })
        .collect())
}

#[tauri::command]
async fn console_app_icon(state: State<'_, AppState>, package: String) -> Res<Option<Vec<u8>>> {
    let (_, s) = session(&state).await?;
    s.get_api("appicon", &package).await
}

/// Adds Android games to the library, with their app icon as a first cover, and marks them
/// as installed on the connected handheld.
#[tauri::command]
async fn import_console_apps(state: State<'_, AppState>, packages: Vec<String>) -> Res<usize> {
    let (device, s) = session(&state).await?;
    let apps = s.apps().await?.ok_or("This console has no Android apps")?;
    let dir = state.data_dir.join("covers");
    std::fs::create_dir_all(&dir).map_err(err)?;
    let mut added = 0;
    for a in apps.into_iter().filter(|a| packages.contains(&a.package)) {
        let icon = s.get_api("appicon", &a.package).await.ok().flatten();
        let conn = state.db.lock().unwrap();
        let path = format!("android://{}", a.package);
        let n = conn
            .execute(
                "INSERT OR IGNORE INTO games(path, file_name, title, system, size, added_at)
                 VALUES(?1, ?2, ?3, 'Android', 0, ?4)",
                rusqlite::params![path, a.package, a.label, db::now()],
            )
            .map_err(err)?;
        added += n;
        let (id, cover): (i64, Option<String>) = conn
            .query_row("SELECT id, cover FROM games WHERE path=?1", [&path], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(err)?;
        if cover.is_none() {
            if let Some(png) = icon {
                let dst = dir.join(format!("{id}-{}.png", db::now()));
                std::fs::write(&dst, png).map_err(err)?;
                conn.execute("UPDATE games SET cover=?2 WHERE id=?1", rusqlite::params![id, dst.to_string_lossy()])
                    .map_err(err)?;
            }
        }
        conn.execute(
            "INSERT OR IGNORE INTO game_devices(game_id, device_id) VALUES(?1, ?2)",
            rusqlite::params![id, device],
        )
        .map_err(err)?;
    }
    Ok(added)
}

/// The game's name in the names of its cover: that of its file without the extension, or that of its folder.
fn cover_stem(g: &db::Game) -> &str {
    if g.system.as_deref() == Some(scummvm::FOLDER) { &g.file_name } else { saves::stem(&g.file_name) }
}

/// Where the folder of a ScummVM game is on the console: at the top ("") or on a shelf ("LucasArts/"). None if it is not there.
async fn shelf_of(s: &hare::Session, g: &db::Game) -> Res<Option<String>> {
    let top = format!("roms/{}", scummvm::FOLDER);
    let list = |dir: String| async move {
        match s.list(&dir).await {
            Ok(l) => Ok(l.into_iter().filter(|e| e.dir && !e.name.starts_with('.')).map(|e| e.name).collect::<Vec<_>>()),
            Err(e) if e.contains("not found") => Ok(vec![]),
            Err(e) => Err(e),
        }
    };
    let is_it = |n: &String| n.eq_ignore_ascii_case(&g.file_name);
    let dirs = list(top.clone()).await?;
    if dirs.iter().any(is_it) {
        return Ok(Some(String::new()));
    }
    for d in dirs {
        if list(format!("{top}/{d}")).await?.iter().any(is_it) {
            return Ok(Some(format!("{d}/")));
        }
    }
    Ok(None)
}

/// Files that must travel with a ROM: tracks of a .cue/.gdi, the disc of a .ccd/.mds, discs of an
/// .m3u and their tracks. Only those that are there.
fn companion_files(main: &Path) -> Vec<PathBuf> {
    let mut out = needed_files(main);
    out.retain(|p| p.is_file());
    out
}

/// The same, with those that are missing.
fn needed_files(main: &Path) -> Vec<PathBuf> {
    let Some(dir) = main.parent() else { return vec![] };
    if main.is_dir() {
        return scummvm::files_of(main).into_iter().map(|(_, p)| p).collect();
    }
    let mut out = Vec::new();
    for name in scan::referenced(main) {
        let p = dir.join(name);
        if main.extension().is_some_and(|e| e.eq_ignore_ascii_case("m3u")) {
            out.extend(needed_files(&p));
        }
        out.push(p);
    }
    out
}

fn cover_png(path: &Path) -> Res<Vec<u8>> {
    let is_png = path.extension().map(|e| e.eq_ignore_ascii_case("png")).unwrap_or(false);
    if is_png {
        return std::fs::read(path).map_err(err);
    }
    let img = image::open(path).map_err(|e| format!("Cover {}: {e}", path.display()))?;
    let mut buf = std::io::Cursor::new(Vec::new());
    img.write_to(&mut buf, image::ImageFormat::Png).map_err(err)?;
    Ok(buf.into_inner())
}

/// How far sending or downloading is.
#[derive(Serialize, Clone)]
struct Progress {
    game_id: i64,
    title: String,
    file: String,
    /// Of all the games together, so it never goes back.
    sent: u64,
    total: u64,
    index: usize,
    count: usize,
}

#[derive(Serialize)]
struct SendResult {
    id: i64,
    title: String,
    ok: bool,
    error: Option<String>,
    /// What is left to do on the console.
    note: Option<String>,
}

#[tauri::command]
async fn send_to_console<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>, ids: Vec<i64>) -> Res<Vec<SendResult>> {
    let (device, s) = session(&state).await?;
    let _changes = CardChanges::begin(&state);
    let room = s.space().await;
    let mut sent = BTreeMap::new();
    let mut results = Vec::new();
    let mut gone = None;
    let count = ids.len();
    // Everything is looked at first, to know how much there is to send in all.
    let mut parcels = Vec::new();
    for id in ids {
        let conn = state.db.lock().unwrap();
        let game = db::get_game(&conn, id).map_err(err)?;
        let unread = join_discs_of(&conn, &game)?.iter().any(|d| systems::must_convert(game.system.as_deref().unwrap_or(""), d));
        drop(conn);
        let files = if unread { Err(CONVERT_FIRST.into()) } else { files_to_send(&game) };
        parcels.push((game, files));
    }
    let bytes = |files: &Res<Vec<(PathBuf, u64)>>| files.iter().flatten().map(|(_, size)| size).sum::<u64>();
    let total = parcels.iter().map(|(_, files)| bytes(files)).sum();
    let mut before = 0;
    for (index, (game, files)) in parcels.into_iter().enumerate() {
        let (id, size) = (game.id, bytes(&files));
        let at = Progress { game_id: id, title: game.title.clone(), file: String::new(), sent: before, total, index, count };
        // Also if it fails: the next game begins where this one would have ended.
        before += size;
        let r = match (&gone, files) {
            (Some(why), _) => Err(format!("Not sent: {why}")),
            (None, Err(why)) => {
                results.push(SendResult { id, title: game.title, ok: false, error: Some(why), note: None });
                continue;
            }
            (None, Ok(files)) => send_one(&app, &s, &game, &files, at).await,
        };
        if r.is_err() && gone.is_none() {
            // No use trying the other games on a console that is not there any more.
            gone = match s.check().await {
                hare::Health::Ok => None,
                hare::Health::Offline => Some("the console went offline"),
                hare::Health::Denied => Some("the console has a new PIN"),
            };
        }
        if r.is_ok() {
            *sent.entry(game.system.clone().unwrap_or_default()).or_default() += size;
            let conn = state.db.lock().unwrap();
            conn.execute("UPDATE games SET last_sent_at=?1 WHERE id=?2", rusqlite::params![db::now(), id]).map_err(err)?;
            conn.execute("INSERT OR IGNORE INTO game_devices(game_id, device_id) VALUES(?1,?2)", [id, device])
                .map_err(err)?;
        }
        let note = r.as_ref().ok().and_then(|cover| cover.clone().or_else(|| send_note(&game)));
        results.push(SendResult { id, title: game.title.clone(), ok: r.is_ok(), error: r.err(), note });
    }
    update_space(&state, device, &s, room, &sent).await?;
    Ok(results)
}

/// Notes how much room is left after `games` (bytes by system) were sent or deleted. `before` is from just before that.
async fn update_space(state: &State<'_, AppState>, device: i64, s: &hare::Session, before: Option<Vec<space::Volume>>, games: &BTreeMap<String, u64>) -> Res<()> {
    let (Some(before), Some(volumes)) = (before, s.space().await) else { return Ok(()) };
    let conn = state.db.lock().unwrap();
    let known = db::get_device(&conn, device).map_err(err)?.space.map(|s| s.used).unwrap_or_default();
    let used = space::after(known, &before, &volumes, games);
    db::set_space(&conn, device, &Space { at: db::now(), volumes, used }).map_err(err)
}

/// How many bytes these games would take on the connected console. Those that are there already, or cannot be sent, take none.
#[tauri::command]
async fn send_size(state: State<'_, AppState>, ids: Vec<i64>) -> Res<u64> {
    let (device, _) = session(&state).await?;
    let games = {
        let conn = state.db.lock().unwrap();
        ids.into_iter().map(|id| db::get_game(&conn, id)).collect::<rusqlite::Result<Vec<_>>>().map_err(err)?
    };
    let sizes = move || games.iter().filter(|g| !g.devices.contains(&device)).filter_map(|g| files_to_send(g).ok()).flatten().map(|(_, size)| size).sum();
    tauri::async_runtime::spawn_blocking(sizes).await.map_err(err)
}

const CONVERT_FIRST: &str = "Not sent: the console does not read .ccd images of PlayStation. Convert it first: right-click the game, \"Convert disc to _mixed (.bin + .cue)…\", then send it again.";

/// Azahar lists cartridge images by itself, but a .cia has to be installed.
fn send_note(g: &db::Game) -> Option<String> {
    if g.system.as_deref() == Some(scummvm::FOLDER) {
        return Some("If ScummVM on the handheld does not list this game yet, add it there once: Add Game, then choose its folder.".into());
    }
    if g.system.as_deref() != Some(saves::N3DS) {
        return None;
    }
    if g.encrypted {
        return Some("This file is encrypted, and Azahar does not open encrypted games. It needs a decrypted copy.".into());
    }
    let ext = g.file_name.rsplit('.').next().unwrap_or("").to_lowercase();
    matches!(ext.as_str(), "cia" | "zcia").then(|| "Now install it in Azahar (Install CIA), then it can be played.".into())
}

/// The folder of its own a game gets on the console: one that has several files. TortOS shows such a
/// folder as one game, while next to each other every disc of an .m3u would be a game too. Games in
/// one file stay outside: older TortOS versions do not look for cartridges in folders. The folder is
/// called like the file, because the cover goes by the one and the saves by the other.
fn own_folder(file_name: &str, files: usize) -> Option<&str> {
    let ext = file_name.rsplit('.').next().unwrap_or("").to_lowercase();
    // Not for an .mds, which TortOS does not find in a folder.
    let ok = files > 1 && matches!(ext.as_str(), "m3u" | "cue" | "ccd" | "gdi");
    Some(saves::stem(file_name).trim_end_matches(['.', ' '])).filter(|f| ok && !f.is_empty())
}

/// Where a game goes on the console, as "" or "Game/": where it already is, or its own folder.
async fn place_for(s: &hare::Session, folder: &str, g: &db::Game, files: usize, top: &[String]) -> Res<String> {
    let Some(own) = own_folder(&g.file_name, files) else { return Ok(String::new()) };
    if top.contains(&g.file_name) {
        return Ok(String::new());
    }
    let there = if g.devices.is_empty() { None } else { games_in(s, folder).await?.into_iter().find(|(_, f)| *f == g.file_name) };
    Ok(there.map_or(format!("{own}/"), |(dir, _)| dir))
}

/// The files of a game and their sizes, or why it cannot be sent.
fn files_to_send(g: &db::Game) -> Res<Vec<(PathBuf, u64)>> {
    if g.system.is_none() {
        return Err("No system set: pick one in the game panel".into());
    }
    let main = PathBuf::from(&g.path);
    if !main.exists() {
        return Err(format!("File not found: {}", main.display()));
    }
    let is_folder = main.is_dir();
    let mut files = needed_files(&main);
    if let Some(f) = files.iter().find(|f| !f.is_file()) {
        return Err(format!("Not sent, a file of this game is missing: {}", f.display()));
    }
    if is_folder && files.is_empty() {
        return Err(format!("There are no files in {}", main.display()));
    }
    if !is_folder {
        files.push(main); // the playlist/cue goes last so the shelf never sees it half-uploaded
    }
    Ok(files.into_iter().map(|f| { let size = f.metadata().map_or(0, |m| m.len()); (f, size) }).collect())
}

/// `overall` is where the whole upload is when this game begins. Ok is a remark, if there is one.
async fn send_one<R: Runtime>(app: &AppHandle<R>, s: &hare::Session, g: &db::Game, files: &[(PathBuf, u64)], mut overall: Progress) -> Res<Option<String>> {
    let folder = g.system.clone().ok_or("No system set: pick one in the game panel")?;
    let main = PathBuf::from(&g.path);
    let is_folder = main.is_dir();
    let base_dir = main.parent().unwrap().to_path_buf();
    let bytes: u64 = files.iter().map(|(_, size)| size).sum();
    log!("sending \"{}\" to {}: {} files, {} MB, from {}", g.title, s.base, files.len(), bytes >> 20, main.display());
    s.mkdir(&format!("roms/{folder}")).await?;
    let top: Vec<String> = match s.list(&format!("roms/{folder}")).await {
        Ok(l) => l.into_iter().filter(|e| !e.dir).map(|e| e.name).collect(),
        Err(e) if e.contains("not found") => vec![],
        Err(e) => return Err(e),
    };
    let at = if !is_folder {
        place_for(s, &folder, g, files.len(), &top).await?
    } else if g.devices.is_empty() {
        String::new()
    } else {
        shelf_of(s, g).await?.unwrap_or_default()
    };
    let mut made = std::collections::HashSet::new();
    for (f, size) in files {
        let rel = f.strip_prefix(&base_dir).unwrap_or(f).to_string_lossy().replace('\\', "/");
        let rel = format!("{at}{rel}");
        for (i, _) in rel.match_indices('/') {
            if made.insert(rel[..i].to_string()) {
                s.mkdir(&format!("roms/{folder}/{}", &rel[..i])).await?;
            }
        }
        let remote = format!("roms/{folder}/{rel}");
        overall.file = rel;
        let (app2, now, size) = (app.clone(), overall.clone(), *size);
        s.put_file(&remote, f, move |sent, _| {
            // The file may have grown since it was counted.
            let _ = app2.emit("upload-progress", Progress { sent: now.sent + sent.min(size), ..now.clone() });
        })
        .await?;
        overall.sent += size;
    }
    // The game is there and playable: without its cover it still counts as sent.
    let cover = send_cover(s, g, &folder, if is_folder { "" } else { at.trim_end_matches('/') }).await;
    if let Err(e) = &cover {
        log!("cover of \"{}\" NOT sent: {e}", g.title);
    }
    let loose = !at.is_empty() && playlists::discs_of(&main).iter().any(|d| d.file_name().is_some_and(|n| top.contains(&n.to_string_lossy().to_string())));
    let loose = loose.then(|| format!("Its discs are also in Roms/{folder} by themselves, from before. To clear them away, delete the game from the console and send it again."));
    Ok(cover.err().map(|e| format!("the game is there, but its cover was not sent: {e}")).or(loose))
}

/// TortOS looks for the cover by the name of the game's own folder, if it has one.
async fn send_cover(s: &hare::Session, g: &db::Game, folder: &str, own: &str) -> Res<()> {
    let Some(cover) = g.cover.as_ref().map(PathBuf::from).filter(|c| c.is_file()) else { return Ok(()) };
    let png = cover_png(&cover)?;
    s.mkdir(&format!("roms/{folder}/.media")).await?;
    let name = if own.is_empty() { cover_stem(g) } else { own };
    s.put_bytes(&format!("roms/{folder}/.media/{name}.png"), png).await
}

// ---------- downloading games that are only on the console ----------

#[derive(Serialize, Debug)]
struct Folder {
    path: String,
    free: Option<u64>,
}

fn folder(path: &Path) -> Folder {
    Folder { path: path.to_string_lossy().to_string(), free: pull::free_space(path) }
}

#[derive(Serialize, Debug)]
struct OnlyThere {
    games: Vec<pull::Found>,
    /// Where the games of a system are on the PC. The others get a folder of their own in one of `roots`.
    places: HashMap<String, Folder>,
    /// Library folders that are there now.
    roots: Vec<Folder>,
    /// Folders and files on the console that could not be looked at.
    problems: Vec<String>,
    /// When the console was looked at, if this is only what was there then.
    since: Option<i64>,
}

/// What was on the card of a console at the last look, so that opening the list does not take a new look.
#[derive(Default)]
struct LastLook {
    card: Option<(i64, pull::Card)>,
    /// Goes up when the card changes. A look that began before that is not kept.
    changes: u64,
}

/// While it exists, the app changes games on the console. What was seen there before is forgotten.
struct CardChanges<'a>(&'a AppState);

impl<'a> CardChanges<'a> {
    fn begin(state: &'a AppState) -> Self {
        forget_card(state);
        CardChanges(state)
    }
}

impl Drop for CardChanges<'_> {
    fn drop(&mut self) {
        forget_card(self.0);
    }
}

/// What was on a console, kept for the next connection.
#[derive(Serialize, serde::Deserialize)]
struct SavedCard {
    at: i64,
    card: pull::Card,
}

fn card_file(state: &AppState, device: i64) -> PathBuf {
    state.data_dir.join("console-cards").join(format!("{device}.json"))
}

fn saved_card(state: &AppState, device: i64) -> Option<SavedCard> {
    serde_json::from_slice(&std::fs::read(card_file(state, device)).ok()?).ok()
}

/// Without it the next connection only shows its list later.
fn save_card(state: &AppState, device: i64, card: &pull::Card) {
    let file = card_file(state, device);
    let write = || -> Res<()> {
        std::fs::create_dir_all(state.data_dir.join("console-cards")).map_err(err)?;
        std::fs::write(&file, serde_json::to_vec(&SavedCard { at: db::now(), card: card.clone() }).map_err(err)?).map_err(err)
    };
    if let Err(e) = write() {
        log!("{} NOT written: {e}", file.display());
    }
}

fn forget_card(state: &AppState) -> u64 {
    let mut last = state.last_look.lock().unwrap();
    last.card = None;
    last.changes += 1;
    last.changes
}

/// `changes` as it was when the look began.
fn keep_card(state: &AppState, changes: u64, device: i64, card: pull::Card) {
    let mut last = state.last_look.lock().unwrap();
    if last.changes == changes {
        save_card(state, device, &card);
        last.card = Some((device, card));
    }
}

/// A folder just chosen for new systems.
#[tauri::command]
fn folder_info(path: String) -> Folder {
    folder(Path::new(&path))
}

fn library(state: &AppState) -> Res<pull::Library> {
    let conn = state.db.lock().unwrap();
    let roots = db::list_roots(&conn).map_err(err)?.into_iter().map(PathBuf::from).collect();
    Ok(pull::Library { roots, games: db::list_games(&conn).map_err(err)? })
}

/// Games on the connected console that this PC does not have. Looks at the console itself only
/// if that was not done since something changed there; `console_refresh` always does.
#[tauri::command]
async fn console_only<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>) -> Res<OnlyThere> {
    let (device, s) = session(&state).await?;
    let (card, changes) = {
        let last = state.last_look.lock().unwrap();
        (last.card.clone().filter(|(d, _)| *d == device).map(|(_, c)| c), last.changes)
    };
    let (games, card) = pull::look(&s, library(&state)?, card, |at| {
        let _ = app.emit("console-progress", at);
    })
    .await?;
    let problems = card.problems.clone();
    keep_card(&state, changes, device, card);
    log!("only on the console: {} games; not looked at: {problems:?}", games.len());
    *state.only_there.lock().unwrap() = (device, games.clone());
    Ok(only_there(&library(&state)?, games, problems, None))
}

fn only_there(lib: &pull::Library, games: Vec<pull::Found>, problems: Vec<String>, since: Option<i64>) -> OnlyThere {
    let systems: std::collections::HashSet<&String> = games.iter().map(|g| &g.system).collect();
    let places = systems.into_iter().filter_map(|s| Some((s.clone(), folder(&lib.system_dir(s)?)))).collect();
    let roots = lib.roots.iter().filter(|r| r.is_dir()).map(|r| folder(r)).collect();
    OnlyThere { games, places, roots, problems, since }
}

/// The same from the last look at this console, to have something to show while a new one runs. Does not ask the
/// console, and nothing can be downloaded by it. None if there was no look, or it does not say enough.
#[tauri::command]
async fn console_only_saved(state: State<'_, AppState>) -> Res<Option<OnlyThere>> {
    let (device, _) = session(&state).await?;
    let Some(SavedCard { at, card }) = saved_card(&state, device) else { return Ok(None) };
    let lib = library(&state)?;
    let look = move || Ok(pull::look_back(&lib, &card)?.map(|games| only_there(&lib, games, card.problems.clone(), Some(at))));
    tauri::async_runtime::spawn_blocking(look).await.map_err(err)?
}

#[derive(Serialize, Default, Debug)]
struct DownloadResult {
    /// The new games in the library.
    ids: Vec<i64>,
    downloaded: usize,
    bytes: u64,
    errors: Vec<String>,
    stopped: bool,
}

#[derive(Serialize, Clone)]
struct CoverProgress {
    done: usize,
    total: usize,
    title: String,
}

/// Downloads games `console_only` has found into the library and scans it. `root` is the folder for systems
/// that have none yet. It becomes a library folder if games were put into it and it is not inside one. Never writes over a file, never changes anything on the console.
#[tauri::command]
async fn download_from_console<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>, paths: Vec<String>, root: String) -> Res<DownloadResult> {
    let (device, s) = session(&state).await?;
    let games: Vec<pull::Found> = {
        let found = state.only_there.lock().unwrap();
        let pick = |p: &String| found.1.iter().find(|f| f.path == *p && f.lacks.is_none()).cloned();
        paths.iter().map(pick).collect::<Option<_>>().filter(|_| found.0 == device).ok_or("The list is out of date. Open it again.")?
    };
    let lib = library(&state)?;
    let root = PathBuf::from(root);
    if !root.is_absolute() || !root.is_dir() {
        return Err("Choose a folder that is there now".into());
    }
    state.stop_download.store(false, Ordering::Relaxed);
    let mut res = DownloadResult::default();
    let mut done: Vec<(&pull::Found, Vec<PathBuf>)> = Vec::new();
    let (count, total) = (games.len(), games.iter().map(|g| g.size).sum());
    let mut before = 0;
    // A file that is asked for again after a break begins anew, but what is shown does not go back.
    let top = AtomicU64::new(0);
    for (index, g) in games.iter().enumerate() {
        let progress = |sent: u64, file: &str| {
            let sent = top.fetch_max(before + sent, Ordering::Relaxed).max(before + sent);
            let _ = app.emit("download-progress", Progress { game_id: 0, title: g.title.clone(), file: file.into(), sent, total, index, count });
        };
        let r = match lib.places(g, &root) {
            Ok(to) => download_one(&s, g, &to, &state.stop_download, progress).await.map(|n| (n, to)),
            Err(e) => Err(e),
        };
        before += g.size;
        match r {
            Ok((n, to)) => {
                res.downloaded += 1;
                res.bytes += n;
                done.push((g, to));
            }
            Err(_) if state.stop_download.load(Ordering::Relaxed) => {
                res.stopped = true;
                break;
            }
            Err(e) => {
                res.errors.push(format!("{}: {e}", g.title));
                // No use trying the other games on a console that is not there any more.
                let gone = match s.check().await {
                    hare::Health::Ok => continue,
                    hare::Health::Offline => "the console went offline",
                    hare::Health::Denied => "the console has a new PIN",
                };
                let left = count - index - 1;
                if left > 0 {
                    res.errors.push(format!("{left} more not downloaded: {gone}"));
                }
                break;
            }
        }
    }
    if !res.errors.is_empty() {
        // Maybe the files are not there any more.
        forget_card(&state);
    }
    if done.is_empty() {
        return Ok(res);
    }
    if !lib.roots.iter().any(|r| root.starts_with(r)) && done.iter().any(|(_, to)| to.iter().any(|p| p.starts_with(&root))) {
        db::add_root(&state.db.lock().unwrap(), &root.to_string_lossy()).map_err(err)?;
        log!("new library folder: {}", root.display());
    }
    scan_library(app.clone(), state.clone()).await?;
    let all = library(&state)?.games;
    let mut pictures = pull::Pictures::default();
    let count = done.len();
    for (n, (f, to)) in done.into_iter().enumerate() {
        let _ = app.emit("cover-progress", CoverProgress { done: n, total: count, title: f.title.clone() });
        // A playlist the scan made has no file among the downloaded ones, but its discs are.
        let at = |g: &&db::Game| {
            let p = Path::new(&g.path);
            to.iter().any(|t| t.starts_with(p)) || playlists::discs_of(p).iter().any(|d| to.contains(d))
        };
        let Some(g) = all.iter().find(at) else {
            res.errors.push(format!("{}: downloaded, but the scan did not take it for a game: {}", f.title, to.last().map(|p| p.display().to_string()).unwrap_or_default()));
            continue;
        };
        // Stop leaves out the rest of the covers; the games are here already.
        if g.cover.is_none() && !state.stop_download.load(Ordering::Relaxed) {
            if let Err(e) = fetch_cover(&state, &s, &pictures.of(&s, f).await, g.id).await {
                log!("cover of \"{}\" NOT received: {e}", g.title);
            }
        }
        state
            .db
            .lock()
            .unwrap()
            .execute("INSERT OR IGNORE INTO game_devices(game_id, device_id) VALUES(?1,?2)", [g.id, device])
            .map_err(err)?;
        res.ids.push(g.id);
    }
    Ok(res)
}

#[tauri::command]
fn cancel_download(state: State<AppState>) {
    state.stop_download.store(true, Ordering::Relaxed);
}

/// All files of a game or none: what came before a failure is taken away again. Returns the bytes downloaded.
async fn download_one(s: &hare::Session, g: &pull::Found, to: &[PathBuf], stop: &AtomicBool, progress: impl Fn(u64, &str)) -> Res<u64> {
    for (f, p) in g.files.iter().zip(to) {
        if p.metadata().is_ok_and(|m| m.is_dir() || m.len() != f.size) {
            return Err(format!("there is another file with this name: {}", p.display()));
        }
    }
    let need: u64 = g.files.iter().zip(to).filter(|(_, p)| !p.exists()).map(|(f, _)| f.size).sum();
    if to.first().and_then(|p| pull::free_space(p)).is_some_and(|free| free < need + (64 << 20)) {
        return Err(format!("not enough space on the disk, it needs {} MB", need.div_ceil(1 << 20)));
    }
    let (mut made, mut dirs) = (Vec::new(), Vec::new());
    let r = download_files(s, g, to, stop, progress, &mut made, &mut dirs).await;
    if r.is_err() {
        for p in &made {
            let _ = std::fs::remove_file(p);
        }
        // Only empty ones go.
        for d in dirs.iter().rev() {
            let _ = std::fs::remove_dir(d);
        }
    }
    r.map(|()| need)
}

async fn download_files(
    s: &hare::Session, g: &pull::Found, to: &[PathBuf], stop: &AtomicBool, progress: impl Fn(u64, &str), made: &mut Vec<PathBuf>, dirs: &mut Vec<PathBuf>,
) -> Res<()> {
    let mut before = 0;
    for (f, p) in g.files.iter().zip(to) {
        let name = f.path.rsplit('/').next().unwrap_or(&f.path);
        progress(before, name);
        if p.exists() {
            log!("{} is there already, with the same size", p.display());
            before += f.size;
            continue;
        }
        let dir = p.parent().ok_or("no folder to save to")?;
        let new: Vec<&Path> = dir.ancestors().take_while(|d| !d.exists()).collect();
        dirs.extend(new.into_iter().rev().map(Path::to_path_buf));
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let part = p.with_file_name(format!("{}.download", p.file_name().unwrap_or_default().to_string_lossy()));
        if part.exists() {
            return Err(format!("there is an unfinished download, delete it first: {}", part.display()));
        }
        let remote = format!("roms/{}", f.path);
        // A short break in the Wi-Fi should not cost a game of several discs.
        for again in [true, false] {
            let (mut got, mut shown) = (0, 0);
            let r = s
                .get_file(&remote, &part, stop, |n| {
                    got += n;
                    if got - shown >= 512 * 1024 || got == f.size {
                        shown = got;
                        progress(before + got, name);
                    }
                })
                .await;
            let r = r.and_then(|()| if p.exists() { Err(format!("there is another file with this name: {}", p.display())) } else { std::fs::rename(&part, p).map_err(err) });
            let Err(e) = r else { break };
            let _ = std::fs::remove_file(&part);
            if !again || stop.load(Ordering::Relaxed) || p.exists() || s.check().await != hare::Health::Ok {
                return Err(e);
            }
        }
        made.push(p.clone());
        before += f.size;
    }
    Ok(())
}

async fn fetch_cover(state: &State<'_, AppState>, s: &hare::Session, places: &[String], id: i64) -> Res<()> {
    for place in places {
        let Ok(Some(data)) = s.download(&format!("roms/{place}")).await else { continue };
        if image::guess_format(&data).is_err() {
            continue;
        }
        let dir = state.data_dir.join("covers");
        std::fs::create_dir_all(&dir).map_err(err)?;
        let file = dir.join(format!("{id}-{}.png", db::now()));
        std::fs::write(&file, data).map_err(err)?;
        state.db.lock().unwrap().execute("UPDATE games SET cover=?1 WHERE id=?2", rusqlite::params![file.to_string_lossy(), id]).map_err(err)?;
        break;
    }
    Ok(())
}

#[derive(Serialize, Default)]
struct RemoveResult {
    removed: usize,
    files: usize,
    errors: Vec<String>,
}

/// Delete games (ROM, its tracks or discs, and the cover) from the connected console.
/// Saves and save states stay on the console.
#[tauri::command]
async fn remove_from_console(state: State<'_, AppState>, ids: Vec<i64>) -> Res<RemoveResult> {
    let (device, s) = session(&state).await?;
    let _changes = CardChanges::begin(&state);
    let room = s.space().await;
    let mut deleted = BTreeMap::new();
    let mut res = RemoveResult::default();
    for id in ids {
        let g = db::get_game(&state.db.lock().unwrap(), id).map_err(err)?;
        let Some(folder) = g.system.clone() else {
            res.errors.push(format!("{}: no system set", g.title));
            continue;
        };
        let main = PathBuf::from(&g.path);
        let base_dir = main.parent().map(Path::to_path_buf).unwrap_or_default();
        // The playlist/cue goes first, so the shelf never lists a game whose tracks are half gone.
        let files = match games_in(&s, &folder).await {
            Ok(f) => f,
            Err(e) => {
                res.errors.push(format!("{}: {e}", g.title));
                continue;
            }
        };
        // At the top, or in a folder of its own.
        let is_folder = folder == scummvm::FOLDER && !main.is_file();
        if is_folder && !main.is_dir() {
            res.errors.push(format!("{}: its folder is not on the PC, so it is not known which files on the console are its own", g.title));
            continue;
        }
        let at = if is_folder {
            match shelf_of(&s, &g).await {
                Ok(at) => at.unwrap_or_default(),
                Err(e) => {
                    res.errors.push(format!("{}: {e}", g.title));
                    continue;
                }
            }
        } else {
            files.iter().filter(|(_, f)| *f == g.file_name).map(|(d, _)| d.as_str()).min().unwrap_or("").to_string()
        };
        let mut rels = if is_folder { vec![] } else { vec![g.file_name.clone()] };
        let mut subdirs = std::collections::BTreeSet::new();
        for f in companion_files(&main) {
            let rel = f.strip_prefix(&base_dir).unwrap_or(&f).to_string_lossy().replace('\\', "/");
            if let Some((parent, _)) = rel.rsplit_once('/') {
                subdirs.insert(parent.to_string());
                if is_folder {
                    subdirs.extend(parent.match_indices('/').map(|(i, _)| parent[..i].to_string()));
                }
            }
            rels.push(rel);
        }
        let stem = cover_stem(&g).to_string();
        let mut gone = 0;
        let mut failed = false;
        for rel in &rels {
            match s.delete(&format!("roms/{folder}/{at}{rel}")).await {
                Ok(true) => gone += 1,
                Ok(false) => {}
                Err(e) => {
                    res.errors.push(format!("{}: {e}", g.title));
                    failed = true;
                    break;
                }
            }
        }
        if failed {
            continue;
        }
        // Discs sent by themselves, before they were one game.
        let parts: Vec<&str> = rels.iter().filter_map(|r| r.rsplit('/').next()).collect();
        let is_list = !playlists::discs_of(&main).is_empty();
        for (_, f) in files.iter().filter(|(d, f)| is_list && d.is_empty() && parts.contains(&f.as_str())) {
            match s.delete(&format!("roms/{folder}/{f}")).await {
                Ok(there) => gone += there as usize,
                Err(e) => {
                    res.errors.push(format!("{}: {e}", g.title));
                    failed = true;
                    break;
                }
            }
            let _ = s.delete(&format!("roms/{folder}/.media/{}.png", saves::stem(f))).await;
        }
        if failed {
            continue;
        }
        if !at.is_empty() && !is_folder {
            let _ = s.delete(&format!("roms/{folder}/.media/{}.png", at.trim_end_matches('/'))).await;
        }
        let _ = s.delete(&format!("roms/{folder}/{at}.media/{stem}.png")).await;
        let _ = s.delete(&format!("roms/{folder}/.media/{stem}.png")).await;
        // Track folders the game brought along go if they are now empty (the console refuses otherwise).
        for d in subdirs.iter().rev() {
            let _ = s.delete(&format!("roms/{folder}/{at}{d}")).await;
        }
        if !at.is_empty() {
            let _ = s.delete(&format!("roms/{folder}/{at}.media")).await;
            let _ = s.delete(format!("roms/{folder}/{at}").trim_end_matches('/')).await;
        }
        if is_folder && shelf_of(&s, &g).await.is_ok_and(|d| d.is_some()) {
            // Saves, say, if ScummVM was told to keep them there.
            res.errors.push(format!("{}: deleted, but its folder has files the PC does not have, and those were left there", g.title));
        }
        state
            .db
            .lock()
            .unwrap()
            .execute("DELETE FROM game_devices WHERE game_id=?1 AND device_id=?2", [id, device])
            .map_err(err)?;
        // Never 0, or a game without files here would free nothing.
        *deleted.entry(folder).or_default() += 1 + files_to_send(&g).map_or(0, |f| f.iter().map(|(_, size)| size).sum::<u64>());
        res.files += gone;
        res.removed += 1;
    }
    update_space(&state, device, &s, room, &deleted).await?;
    Ok(res)
}

// ---------- scraping ----------

#[derive(Serialize, Clone)]
struct ScrapeProgress {
    done: usize,
    total: usize,
    title: String,
    /// Set once a game is finished: what it got.
    game_id: Option<i64>,
    cover: bool,
    meta: bool,
}

#[derive(Serialize, Default)]
struct ScrapeResult {
    total: usize,
    covers: usize,
    meta: usize,
    not_found: Vec<String>,
    errors: Vec<String>,
}

/// `ids` empty = every game not scraped yet or still without a cover. `force` re-fetches the
/// cover even when the game already has one.
#[tauri::command]
async fn scrape_games<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>, ids: Vec<i64>, force: bool) -> Res<ScrapeResult> {
    let games: Vec<db::Game> = {
        let conn = state.db.lock().unwrap();
        db::list_games(&conn)
            .map_err(err)?
            .into_iter()
            .filter(|g| !g.missing && g.system.is_some())
            .filter(|g| if ids.is_empty() { g.scraped_at.is_none() || g.cover.is_none() } else { ids.contains(&g.id) })
            .collect()
    };
    let cache = state.data_dir.join("scrape-cache");
    let covers_dir = state.data_dir.join("covers");
    std::fs::create_dir_all(&cache).map_err(err)?;
    std::fs::create_dir_all(&covers_dir).map_err(err)?;
    let client = scrape::client();
    let mut res = ScrapeResult { total: games.len(), ..Default::default() };
    // What libretro does not have, if the user gave their ScreenScraper login for the manuals.
    let mut screenscraper = manuals::Creds::load(&state.data_dir);
    let ss_client = manuals::client();
    let mut fresh: std::collections::HashSet<&'static str> = Default::default();
    let mut indexes: HashMap<&'static str, Vec<String>> = HashMap::new();
    let mut metas: HashMap<&'static str, HashMap<String, scrape::Meta>> = HashMap::new();
    let mut serials: HashMap<&'static str, HashMap<String, Vec<String>>> = HashMap::new();

    for (done, g) in games.iter().enumerate() {
        let _ = app.emit("scrape-progress", ScrapeProgress { done, total: res.total, title: g.title.clone(), game_id: None, cover: false, meta: false });
        let is_scummvm = g.system.as_deref() == Some(scummvm::FOLDER);
        let stem = cover_stem(g).to_string();
        let base = scan::strip_suffixes(&stem).to_string();
        let remotes = scrape::catalogs(g.system.as_deref().unwrap_or(""));
        let serial = match g.system.as_deref() {
            Some(saves::PSP) => g.title_id.clone(),
            Some(saves::N3DS) => titles::read(Path::new(&g.path)).and_then(|t| t.product),
            Some(s) => {
                let (s, rom) = (s.to_string(), PathBuf::from(&g.path));
                tokio::task::spawn_blocking(move || serials::read(&s, &rom)).await.ok().flatten()
            }
            None => None,
        }
        .map(|s| scrape::serial_key(&s));
        // ScummVM's own names for the game serve as its serial.
        let serial: Vec<String> = if is_scummvm {
            let dir = PathBuf::from(&g.path);
            tokio::task::spawn_blocking(move || scummvm::ids_of(&dir)).await.unwrap_or_default()
        } else {
            serial.into_iter().collect()
        };
        let mut official: Option<String> = None;
        // Hacks keep the code of the game they were made from, so on these systems a good file name comes first.
        let name_first = !matches!(g.system.as_deref(), Some(saves::PSP | saves::N3DS | scummvm::FOLDER));
        let want_cover = force || g.cover.is_none();
        let mut cover: Option<String> = None;
        let mut meta = scrape::Meta::default();
        let mut failed = None;
        for remote in remotes {
            if want_cover && cover.is_none() && !indexes.contains_key(remote) {
                let names = scrape::cover_index(&client, &cache, remote).await;
                indexes.insert(remote, names.unwrap_or_else(|e| {
                    res.errors.push(e);
                    Vec::new()
                }));
            }
            if meta.is_empty() && !metas.contains_key(remote) {
                metas.insert(remote, scrape::meta_index(&client, &cache, remote).await);
            }
            let need_cover = want_cover && cover.is_none();
            let named = name_first
                && (!need_cover || scrape::by_name(&base, &indexes[remote]).is_some())
                && (!meta.is_empty() || metas[remote].is_empty() || scrape::by_name(&base, metas[remote].keys()).is_some());
            let mut known: &[String] = &[];
            if !serial.is_empty() && !named {
                if !serials.contains_key(remote) {
                    let m = scrape::serial_index(&client, &cache, remote).await;
                    serials.insert(remote, m.unwrap_or_else(|e| {
                        res.errors.push(e);
                        HashMap::new()
                    }));
                }
                known = serial.iter().find_map(|s| serials[remote].get(s)).map_or(&[], |v| v);
                official = known.first().filter(|_| is_scummvm).cloned();
            }
            if need_cover {
                match libretro_cover(&client, &cache, remote, known, &base, name_first, &mut indexes, &mut fresh).await {
                    Ok(Some(png)) => cover = Some(keep_cover(&covers_dir, g.id, &png)?),
                    Ok(None) => {}
                    Err(e) => failed = Some(e),
                }
            }
            if meta.is_empty() {
                let m = &metas[remote];
                if let Some(k) = pick_name(known, &base, name_first, m.keys()) {
                    meta = m[k].clone();
                }
            }
        }
        if want_cover && cover.is_none() && screenscraper.ready() {
            let l = rom_lookup(g).await;
            match manuals::fetch_cover(&ss_client, manuals::BASE, &screenscraper, &l.as_lookup()).await {
                Ok(Some(data)) => cover = Some(keep_cover(&covers_dir, g.id, &data)?),
                Ok(None) => {}
                Err(manuals::Miss::Fatal(e)) => {
                    log!("covers: ScreenScraper stopped: {e}");
                    res.errors.push(e);
                    // No use asking for the other games.
                    screenscraper = Default::default();
                }
                Err(e) => log!("cover: {}: {e:?}", g.title),
            }
        }
        if let Some(e) = failed.filter(|_| want_cover && cover.is_none()) {
            res.errors.push(format!("{}: {e}", g.title));
        }
        if cover.is_some() {
            res.covers += 1;
        }
        if !meta.is_empty() {
            res.meta += 1;
        }
        if cover.is_none() && meta.is_empty() && (want_cover || g.genre.is_none()) {
            res.not_found.push(g.title.clone());
        }
        // "indy4cd" says little on a card. A title the user has changed stays.
        let title = official.filter(|_| g.title == scan::clean_title(&g.file_name));
        let conn = state.db.lock().unwrap();
        conn.execute(
            "UPDATE games SET cover=COALESCE(?2, cover), title=COALESCE(?10, title),
               genre=COALESCE(?3, genre), developer=COALESCE(?4, developer), publisher=COALESCE(?5, publisher),
               year=COALESCE(?6, year), players=COALESCE(?7, players), description=COALESCE(?8, description),
               scraped_at=?9 WHERE id=?1",
            rusqlite::params![g.id, cover, meta.genre, meta.developer, meta.publisher, meta.year, meta.players, meta.description, db::now(), title],
        )
        .map_err(err)?;
        drop(conn);
        let _ = app.emit(
            "scrape-progress",
            ScrapeProgress { done: done + 1, total: res.total, title: g.title.clone(), game_id: Some(g.id), cover: cover.is_some(), meta: !meta.is_empty() },
        );
    }
    res.errors.dedup();
    Ok(res)
}

fn pick_name<'a, I: IntoIterator<Item = &'a String> + Clone>(known: &[String], base: &str, name_first: bool, names: I) -> Option<&'a String> {
    let named = if name_first { scrape::by_name(base, names.clone()) } else { None };
    named.or_else(|| scrape::find(known, base, names))
}

/// The cover from one catalog; an error if it has one that did not come. A list of names kept from
/// earlier can have old ones, so then it is asked for again, once per run.
#[allow(clippy::too_many_arguments)]
async fn libretro_cover(
    client: &reqwest::Client, cache: &Path, remote: &'static str, known: &[String], base: &str, name_first: bool,
    indexes: &mut HashMap<&'static str, Vec<String>>, fresh: &mut std::collections::HashSet<&'static str>,
) -> Res<Option<Vec<u8>>> {
    let Some(name) = pick_name(known, base, name_first, &indexes[remote]) else { return Ok(None) };
    let first = scrape::download_cover(client, remote, name).await;
    if let Ok(png) = first {
        return Ok(Some(png));
    }
    if fresh.insert(remote) {
        if let Ok(names) = scrape::fresh_cover_index(client, cache, remote).await {
            indexes.insert(remote, names);
        }
    }
    let names = &indexes[remote];
    let Some(name) = pick_name(known, base, name_first, names) else { return first.map(Some) };
    for other in scrape::with_others(name, names) {
        if let Ok(png) = scrape::download_cover(client, remote, other).await {
            return Ok(Some(png));
        }
    }
    first.map(Some)
}

fn keep_cover(dir: &Path, id: i64, data: &[u8]) -> Res<String> {
    let file = dir.join(format!("{id}-{}.png", db::now()));
    std::fs::write(&file, data).map_err(err)?;
    Ok(file.to_string_lossy().to_string())
}

/// What ScreenScraper is told about a game file.
struct RomLookup {
    file_name: String,
    size: u64,
    crc: Option<String>,
    system: Option<u32>,
}

impl RomLookup {
    fn as_lookup(&self) -> manuals::Lookup<'_> {
        manuals::Lookup { file_name: &self.file_name, size: self.size, crc: self.crc.clone(), system: self.system }
    }
}

async fn rom_lookup(g: &db::Game) -> RomLookup {
    let rom = Path::new(&g.path);
    if g.system.as_deref() == Some(scummvm::FOLDER) {
        return RomLookup { file_name: format!("{}.scummvm", g.title), size: 0, crc: None, system: manuals::system_id(scummvm::FOLDER) };
    }
    // ScreenScraper knows discs, not playlists.
    let disc = playlists::discs_of(rom).into_iter().find(|d| d.is_file());
    let looked = disc.as_deref().unwrap_or(rom).to_path_buf();
    RomLookup {
        file_name: looked.file_name().map_or(g.file_name.clone(), |n| n.to_string_lossy().to_string()),
        size: disc.as_ref().and_then(|d| d.metadata().ok()).map_or(g.size.max(0) as u64, |m| m.len()),
        crc: tokio::task::spawn_blocking(move || manuals::crc32(&looked)).await.ok().flatten(),
        system: g.system.as_deref().and_then(manuals::system_id),
    }
}

// ---------- manuals ----------

#[tauri::command]
fn get_screenscraper(state: State<AppState>) -> manuals::CredsView {
    (&manuals::Creds::load(&state.data_dir)).into()
}

/// A password left out (null) stays as it was.
#[tauri::command]
fn set_screenscraper(state: State<AppState>, dev_id: String, dev_password: Option<String>, user: String, password: Option<String>) -> Res<manuals::CredsView> {
    let mut c = manuals::Creds::load(&state.data_dir);
    c.dev_id = dev_id.trim().to_string();
    c.user = user.trim().to_string();
    if let Some(p) = dev_password {
        c.dev_password = p;
    }
    if let Some(p) = password {
        c.password = p;
    }
    c.save(&state.data_dir)?;
    Ok((&c).into())
}

#[derive(Serialize, Clone)]
struct ManualProgress {
    done: usize,
    total: usize,
    title: String,
    /// Set once a game is finished.
    game_id: Option<i64>,
    found: bool,
}

#[derive(Serialize, Default)]
struct ManualResult {
    total: usize,
    found: usize,
    /// Games that already had one.
    had: usize,
    /// ScreenScraper does not know these games.
    not_found: Vec<String>,
    /// Known games without a manual.
    no_manual: Vec<String>,
    errors: Vec<String>,
    /// Why the rest was not even tried (quota, credentials).
    stopped: Option<String>,
}

#[tauri::command]
async fn download_manuals<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>, ids: Vec<i64>) -> Res<ManualResult> {
    let creds = manuals::Creds::load(&state.data_dir);
    if !creds.ready() {
        return Err("Enter your ScreenScraper developer id and password in Setup first.".into());
    }
    let games: Vec<db::Game> = {
        let conn = state.db.lock().unwrap();
        db::list_games(&conn).map_err(err)?.into_iter().filter(|g| ids.contains(&g.id) && g.system.as_deref() != Some("Android")).collect()
    };
    let client = manuals::client();
    let mut res = ManualResult { total: games.len(), ..Default::default() };
    for (done, g) in games.iter().enumerate() {
        let _ = app.emit("manual-progress", ManualProgress { done, total: res.total, title: g.title.clone(), game_id: None, found: false });
        let mut found = false;
        if g.manual.as_deref().is_some_and(|m| Path::new(m).is_file()) {
            res.had += 1;
        } else if g.missing {
            res.errors.push(format!("{}: the game file is not found", g.title));
        } else {
            let rom = Path::new(&g.path);
            let system = g.system.clone().unwrap_or_default();
            let lookup = rom_lookup(g).await;
            match manuals::fetch(&client, manuals::BASE, &creds, &lookup.as_lookup()).await {
                Ok(pdf) => match manuals::store(&pdf, &manuals::target(rom, &state.data_dir, &system)) {
                    Ok(path) => {
                        let path = path.to_string_lossy().to_string();
                        log!("manual: {} -> {path}", g.title);
                        state.db.lock().unwrap().execute("UPDATE games SET manual=?2 WHERE id=?1", rusqlite::params![g.id, path]).map_err(err)?;
                        res.found += 1;
                        found = true;
                    }
                    Err(e) => res.errors.push(format!("{}: cannot save the manual: {e}", g.title)),
                },
                Err(manuals::Miss::NoGame) => res.not_found.push(g.title.clone()),
                Err(manuals::Miss::NoManual(_)) => res.no_manual.push(g.title.clone()),
                Err(manuals::Miss::Error(e)) => {
                    log!("manual: {}: {e}", g.title);
                    res.errors.push(format!("{}: {e}", g.title));
                }
                Err(manuals::Miss::Fatal(e)) => {
                    log!("manual: stopped: {e}");
                    res.stopped = Some(e);
                    break;
                }
            }
        }
        let _ = app.emit("manual-progress", ManualProgress { done: done + 1, total: res.total, title: g.title.clone(), game_id: Some(g.id), found });
    }
    Ok(res)
}

/// Opens the manual in the system's PDF viewer. A manual that is gone is forgotten.
#[tauri::command]
fn open_manual(app: AppHandle, state: State<AppState>, id: i64) -> Res<()> {
    use tauri_plugin_opener::OpenerExt;
    let manual: Option<String> = {
        let conn = state.db.lock().unwrap();
        conn.query_row("SELECT manual FROM games WHERE id=?1", [id], |r| r.get(0)).map_err(err)?
    };
    let Some(path) = manual.filter(|m| Path::new(m).is_file()) else {
        state.db.lock().unwrap().execute("UPDATE games SET manual=NULL WHERE id=?1", [id]).map_err(err)?;
        return Err("The manual file is gone. Download it again.".into());
    };
    app.opener().open_path(path, None::<&str>).map_err(err)
}

// ---------- walkthroughs ----------

/// The game's page on StrategyWiki, or a search there.
#[tauri::command]
async fn find_walkthrough(state: State<'_, AppState>, id: i64) -> Res<walkthroughs::Page> {
    let title = db::get_game(&state.db.lock().unwrap(), id).map_err(err)?.title;
    walkthroughs::find_page(&manuals::client(), walkthroughs::WIKI, &title).await.inspect_err(|e| log!("walkthrough: {title}: {e}"))
}

/// Keeps a copy of the user's own file with the game.
#[tauri::command(async)]
fn attach_walkthrough(state: State<AppState>, id: i64, src: String) -> Res<db::Game> {
    let g = db::get_game(&state.db.lock().unwrap(), id).map_err(err)?;
    if g.system.as_deref() == Some("Android") {
        return Err("Android games have no file on this PC to keep a walkthrough with.".into());
    }
    let path = walkthroughs::attach(Path::new(&src), Path::new(&g.path), &state.data_dir, g.system.as_deref().unwrap_or(""))?;
    let conn = state.db.lock().unwrap();
    conn.execute("UPDATE games SET walkthrough=?2 WHERE id=?1", rusqlite::params![id, path.to_string_lossy()]).map_err(err)?;
    db::get_game(&conn, id).map_err(err)
}

/// Opens the file in the system's viewer. A file that is gone is forgotten.
#[tauri::command]
fn open_walkthrough(app: AppHandle, state: State<AppState>, id: i64) -> Res<()> {
    use tauri_plugin_opener::OpenerExt;
    let conn = state.db.lock().unwrap();
    let Some(path) = db::get_game(&conn, id).map_err(err)?.walkthrough.filter(|w| Path::new(w).is_file()) else {
        conn.execute("UPDATE games SET walkthrough=NULL WHERE id=?1", [id]).map_err(err)?;
        return Err("The walkthrough file is gone. Attach it again.".into());
    };
    drop(conn);
    app.opener().open_path(path, None::<&str>).map_err(err)
}

/// The copy goes to the Recycle Bin: left in its folder, the next scan would find it again.
#[tauri::command(async)]
fn remove_walkthrough(state: State<AppState>, id: i64) -> Res<db::Game> {
    let path = db::get_game(&state.db.lock().unwrap(), id).map_err(err)?.walkthrough.map(PathBuf::from);
    if let Some(p) = path.filter(|p| p.is_file()) {
        recycle::recycle(&[p])?;
    }
    let conn = state.db.lock().unwrap();
    conn.execute("UPDATE games SET walkthrough=NULL WHERE id=?1", [id]).map_err(err)?;
    db::get_game(&conn, id).map_err(err)
}

// ---------- log ----------

/// An error that the page showed to the user.
#[tauri::command]
fn log_shown(text: String) {
    log!("shown: {}", text.chars().take(4000).collect::<String>());
}

#[tauri::command]
fn log_path() -> Res<String> {
    applog::path().map(|p| p.to_string_lossy().to_string()).ok_or_else(|| "There is no log".into())
}

/// Saves the copy of the log for a bug report and says where it is.
#[tauri::command]
fn log_report() -> Res<String> {
    applog::report().map(|p| p.to_string_lossy().to_string())
}

// ---------- disc images ----------

/// One disc of a game: the game's own file, or one its playlist lists.
#[derive(serde::Deserialize)]
struct JoinDisc {
    id: i64,
    path: String,
}

#[derive(Serialize)]
struct JoinItem {
    id: i64,
    path: String,
    file: String,
    tracks: usize,
    /// Size of the new file.
    bytes: u64,
    kind: discs::Job,
    /// What can be deleted: the separate tracks with their .cue (or the CloneCD files), and the .cue.old of a correction.
    old_files: usize,
    old_bytes: u64,
}

/// What to do with the separate tracks afterwards.
#[derive(serde::Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
enum OldTracks {
    Keep,
    Move,
    Delete,
}

#[derive(Serialize, Default)]
struct JoinPlan {
    items: Vec<JoinItem>,
    /// Discs that are one file already.
    already: usize,
    /// "file: why it cannot be converted".
    skipped: Vec<String>,
}

#[derive(Serialize, Clone)]
struct JoinProgress {
    /// Comparing the tracks with the joined file before they are deleted.
    checking: bool,
    file: String,
    /// Of all the discs together, with the comparing.
    done: u64,
    total: u64,
    index: usize,
    count: usize,
}

#[derive(Serialize, Default)]
struct JoinResult {
    done: usize,
    /// Moved to the Recycle Bin.
    deleted_files: usize,
    deleted_bytes: u64,
    cancelled: bool,
    problems: Vec<String>,
}

/// Which of these games (all if `ids` is empty) are discs with a file per track or CloneCD images. Changes nothing.
#[tauri::command]
async fn join_plan(state: State<'_, AppState>, ids: Vec<i64>) -> Res<JoinPlan> {
    let games = db::list_games(&state.db.lock().unwrap()).map_err(err)?;
    let is_disc = |p: &Path| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("cue") || e.eq_ignore_ascii_case("ccd"));
    let mut discs: Vec<(i64, PathBuf)> = Vec::new();
    {
        let conn = state.db.lock().unwrap();
        for g in games.iter().filter(|g| !g.missing && (ids.is_empty() || ids.contains(&g.id))) {
            let of_game = join_discs_of(&conn, g)?;
            let any = of_game.iter().any(|d| is_disc(d));
            // Asked about this very game: say why it cannot be converted.
            discs.extend(of_game.into_iter().filter(|d| is_disc(d) || (!any && !ids.is_empty())).map(|d| (g.id, d)));
        }
    }
    tauri::async_runtime::spawn_blocking(move || {
        let mut r = JoinPlan::default();
        for (id, disc) in discs {
            let file = disc.file_name().unwrap_or_default().to_string_lossy().to_string();
            match discs::plan(&disc) {
                Ok(p) => {
                    let (old_files, old_bytes) = p.old_files();
                    r.already += (p.job == discs::Job::Tracks) as usize;
                    r.items.push(JoinItem { id, path: disc.to_string_lossy().to_string(), file, tracks: p.tracks, bytes: p.bytes, kind: p.job, old_files, old_bytes });
                }
                Err(discs::Skip::Already) => r.already += 1,
                Err(discs::Skip::Cannot(why)) => r.skipped.push(format!("{file}: {why}")),
            }
        }
        r.items.sort_by(|a, b| a.file.cmp(&b.file));
        r
    })
    .await
    .map_err(err)
}

/// The images of a game that can be converted: its file, or the discs of a playlist the app made
/// (it can put the new files into that one, but does not change anybody else's).
fn join_discs_of(conn: &rusqlite::Connection, g: &db::Game) -> Res<Vec<PathBuf>> {
    let main = PathBuf::from(&g.path);
    let ours = playlists::is_ours(conn, &main).map_err(err)?;
    Ok(if ours { playlists::discs_of(&main) } else { vec![main] })
}

struct Joined {
    cue: PathBuf,
    note: Option<String>,
    deleted: (usize, u64),
}

/// Makes one-file images next to the separate tracks, and points the library at them.
#[tauri::command]
async fn join_tracks<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>, items: Vec<JoinDisc>, old_tracks: OldTracks) -> Res<JoinResult> {
    let stop = state.stop_join.clone();
    stop.store(false, Ordering::Relaxed);
    let (mut res, count) = (JoinResult::default(), items.len());
    // How much there is to read of each disc: once to join it, and once more to compare before deleting.
    let images: Vec<PathBuf> = items.iter().map(|i| PathBuf::from(&i.path)).collect();
    let work = move |i: &PathBuf| discs::plan(i).map_or(0, |p| p.bytes + if old_tracks == OldTracks::Delete { p.old_files().1 } else { 0 });
    let sizes: Vec<u64> = tauri::async_runtime::spawn_blocking(move || images.iter().map(work).collect()).await.map_err(err)?;
    let total: u64 = sizes.iter().sum();
    let mut before = 0;
    for (index, (JoinDisc { id, path }, size)) in items.into_iter().zip(sizes).enumerate() {
        let start = before;
        before += size;
        let disc = PathBuf::from(path);
        let main = {
            let conn = state.db.lock().unwrap();
            let g = db::get_game(&conn, id).map_err(err)?;
            if !join_discs_of(&conn, &g)?.contains(&disc) {
                return Err(format!("{} is not a disc of {}", disc.display(), g.title));
            }
            PathBuf::from(&g.path)
        };
        let file = disc.file_name().unwrap_or_default().to_string_lossy().to_string();
        let is_main = main == disc;
        let (app, stop, name, image) = (app.clone(), stop.clone(), file.clone(), disc);
        let out = tauri::async_runtime::spawn_blocking(move || -> Res<Option<Joined>> {
            let p = match discs::plan(&image) {
                Ok(p) => p,
                Err(discs::Skip::Already) => return Err("it is one file already".into()),
                Err(discs::Skip::Cannot(why)) => return Err(why),
            };
            let mut shown = std::time::Instant::now();
            let mut tell = |checking: bool, done: u64| {
                if shown.elapsed().as_millis() >= 60 || done == size {
                    shown = std::time::Instant::now();
                    let done = start + done.min(size);
                    let _ = app.emit("join-progress", JoinProgress { checking, file: name.clone(), done, total, index, count });
                }
                !stop.load(Ordering::Relaxed)
            };
            if !discs::run(&p, &mut |done| tell(false, done))? {
                return Ok(None);
            }
            let mut j = Joined { cue: p.out_cue.clone(), note: None, deleted: (0, 0) };
            if main != image {
                // Before the old files go: as long as the playlist lists them, they are in use.
                let state = app.state::<AppState>();
                let relinked = playlists::replace_disc(&state.db.lock().unwrap(), &main, &image, &p.out_cue);
                if let Err(e) = relinked {
                    j.note = Some(format!("the old files stay: {e}"));
                    return Ok(Some(j));
                }
            }
            match old_tracks {
                OldTracks::Move => j.note = discs::put_originals_away(&p).err(),
                OldTracks::Delete => match discs::delete_old_files(&p, &recycle::recycle, &mut |done| tell(true, p.bytes + done)) {
                    Ok(true) => j.deleted = p.old_files(),
                    Ok(false) => {}
                    Err(e) => j.note = Some(e),
                },
                OldTracks::Keep => {}
            }
            Ok(Some(j))
        })
        .await
        .map_err(err)?;
        match &out {
            Ok(Some(j)) => log!("joined {file} -> {} (old files deleted: {}{})", j.cue.display(), j.deleted.0, j.note.iter().map(|n| format!(", {n}")).collect::<String>()),
            Ok(None) => log!("joining {file} was stopped"),
            Err(e) => log!("NOT joined {file}: {e}"),
        }
        match out {
            Ok(Some(Joined { cue, note, deleted })) => {
                res.done += 1;
                res.deleted_files += deleted.0;
                res.deleted_bytes += deleted.1;
                res.problems.extend(note.map(|n| format!("{file}: {n}")));
                if is_main {
                    let conn = state.db.lock().unwrap();
                    let name = cue.file_name().unwrap_or_default().to_string_lossy().to_string();
                    let size = std::fs::metadata(&cue).map_or(0, |m| m.len() as i64);
                    // If the library already has the new file as a game of its own, the next scan sorts it out.
                    conn.execute("UPDATE OR IGNORE games SET path=?2, file_name=?3, size=?4 WHERE id=?1", rusqlite::params![id, cue.to_string_lossy(), name, size])
                        .map_err(err)?;
                }
            }
            Ok(None) => {}
            Err(e) => res.problems.push(format!("{file}: {e}")),
        }
        if state.stop_join.load(Ordering::Relaxed) {
            res.cancelled = true;
            break;
        }
    }
    Ok(res)
}

#[tauri::command]
fn cancel_join(state: State<AppState>) {
    state.stop_join.store(true, Ordering::Relaxed);
}

// ---------- save sync ----------

#[derive(Serialize, Clone)]
struct SaveProgress {
    done: usize,
    total: usize,
    title: String,
}

#[derive(Serialize, Default)]
struct BackupResult {
    /// Games that got a new snapshot.
    saved: usize,
    /// Games whose saves had not changed since the last snapshot.
    unchanged: usize,
    /// When the latest of those snapshots was made.
    unchanged_since: Option<i64>,
    /// Games with no saves on the console.
    empty: usize,
    files: usize,
    bytes: u64,
    /// Save files that belong to no library game (backed up under _other/ by "all").
    other_files: usize,
    /// Why saves could not be read, when the console says so.
    notes: Vec<String>,
}

#[derive(Serialize)]
struct SaveBackup {
    id: i64,
    created_at: i64,
    device: String,
    device_id: Option<i64>,
    files: Vec<String>,
    bytes: i64,
    note: String,
    /// Positions in `files` of what is the same in the next newer backup of this console.
    same: Vec<usize>,
    /// Positions of what is new or different since the backup of this console before this one.
    changed: Option<Vec<usize>>,
    /// Nothing at all differs from the backup before this one.
    identical: bool,
}

/// The library can have a game twice (two sets, two folders). On the console both are one game with the
/// same saves, so they share their backups. ?1 is the id of either.
const TWINS: &str = "SELECT t.id FROM games g JOIN games t
    ON t.id=g.id OR (t.system=g.system AND (t.file_name=g.file_name OR t.title_id=g.title_id)) WHERE g.id=?1";

enum Kept {
    /// There are no saves.
    Nothing,
    /// They are what this earlier backup has.
    Same(i64),
    New(usize, u64),
}

/// The newest backup of a game, and the newest one from this console: when and where.
fn latest_backups(conn: &rusqlite::Connection, game_id: i64, device: i64) -> Vec<(i64, PathBuf)> {
    ["", "AND device_id=?2"]
        .iter()
        .filter_map(|of| {
            let sql = format!("SELECT created_at, dir FROM save_backups WHERE game_id IN ({TWINS}) AND ?2=?2 {of} ORDER BY created_at DESC, id DESC LIMIT 1");
            conn.query_row(&sql, [game_id, device], |r| Ok((r.get(0)?, PathBuf::from(r.get::<_, String>(1)?)))).ok()
        })
        .collect()
}

/// The newest backup of a game from this console.
fn backup_before(conn: &rusqlite::Connection, game_id: i64, device: i64) -> Option<saves::Before> {
    let sql = format!("SELECT created_at, dir, files, hashes FROM save_backups WHERE game_id IN ({TWINS}) AND device_id=?2 ORDER BY created_at DESC, id DESC LIMIT 1");
    conn.query_row(&sql, [game_id, device], |r| {
        let (files, hashes): (String, String) = (r.get(2)?, r.get(3)?);
        let hashes = files.lines().map(String::from).zip(hashes.lines().map(String::from)).collect();
        Ok(saves::Before { at: r.get(0)?, dir: PathBuf::from(r.get::<_, String>(1)?), hashes: Some(hashes) })
    })
    .ok()
}

/// Pull one game's saves into a new snapshot (unless nothing changed).
async fn backup_game(state: &State<'_, AppState>, s: &hare::Session, device: i64, g: &db::Game, files: &[saves::Remote], note: &str, downloaded: &mut usize) -> Res<Kept> {
    if files.is_empty() {
        return Ok(Kept::Nothing);
    }
    let before = backup_before(&state.db.lock().unwrap(), g.id, device);
    let (data, n) = saves::fetch(s, files, before.as_ref()).await?;
    *downloaded += n;
    if data.is_empty() {
        return Ok(Kept::Nothing);
    }
    let latest = latest_backups(&state.db.lock().unwrap(), g.id, device);
    if let Some((when, _)) = latest.iter().find(|(_, d)| saves::same_as(d, &data)) {
        return Ok(Kept::Same(*when));
    }
    let system = g.system.clone().unwrap_or_default();
    let dir = saves::snapshot_dir(&state.data_dir.join("save-backups"), &system, &g.file_name);
    let bytes = match latest.last() {
        Some((_, before)) => saves::write_snapshot_after(&dir, &data, before, files)?,
        None => saves::write_snapshot(&dir, &data)?,
    };
    saves::set_times(&dir, files);
    let names: Vec<&str> = data.iter().map(|(p, _)| p.as_str()).collect();
    let hashes: Vec<String> = data.iter().map(|(_, d)| saves::hash(d)).collect();
    state
        .db
        .lock()
        .unwrap()
        .execute(
            "INSERT INTO save_backups(game_id, device_id, created_at, dir, files, bytes, note, hashes) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            rusqlite::params![g.id, device, db::now(), dir.to_string_lossy(), names.join("\n"), bytes as i64, note, hashes.join("\n")],
        )
        .map_err(err)?;
    Ok(Kept::New(data.len(), bytes))
}

/// Back up saves and states from the connected console: for the given games, or for every
/// library game (plus anything unmatched) when `ids` is empty.
#[tauri::command]
async fn backup_saves<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>, ids: Vec<i64>) -> Res<BackupResult> {
    let (device, s) = session(&state).await?;
    let games: Vec<db::Game> = {
        let conn = state.db.lock().unwrap();
        let mut seen = std::collections::HashSet::new();
        db::list_games(&conn)
            .map_err(err)?
            .into_iter()
            .filter(|g| g.system.is_some() && (ids.is_empty() || ids.contains(&g.id)))
            // See TWINS: the same saves once.
            .filter(|g| seen.insert((g.system.clone(), g.title_id.clone().unwrap_or_else(|| g.file_name.clone()))))
            .collect()
    };
    let mut by_system: std::collections::BTreeMap<String, Vec<&db::Game>> = Default::default();
    for g in &games {
        by_system.entry(g.system.clone().unwrap()).or_default().push(g);
    }
    let started = std::time::Instant::now();
    let mut downloaded = 0;
    let mut res = BackupResult::default();
    let mut other: Vec<saves::Remote> = Vec::new();
    let total = games.len();
    let mut done = 0;
    // Saves kept flat in saves/ (older TortOS) are read once and shared by every system.
    let root = saves::root_saves(&s).await?;
    let mut root_used: std::collections::HashSet<String> = Default::default();
    for (system, gs) in &by_system {
        let mut all = saves::console_files(&s, system).await?;
        all.extend(root.iter().filter(|r| !root_used.contains(&r.path)).cloned());
        let (by_rom, rest) = if system == scummvm::FOLDER {
            if !ids.is_empty() {
                res.notes.extend(emulator_place(&s, "saves", system, "0").await.err());
            }
            // Asked for some games only, the saves of the others must still find their owners.
            let everyone = {
                let conn = state.db.lock().unwrap();
                db::list_games(&conn).map_err(err)?.into_iter().filter(|g| g.system.as_deref() == Some(scummvm::FOLDER)).collect::<Vec<_>>()
            };
            let owned = scummvm_ids(&state.data_dir, &everyone).await?;
            let (by, rest) = scummvm::group(&all, &owned.iter().map(|(n, i)| (n.as_str(), i.clone())).collect::<Vec<_>>());
            (gs.iter().filter_map(|g| Some((g.file_name.as_str(), by.get(g.file_name.as_str())?.clone()))).collect(), rest)
        } else if saves::by_id(system).is_some() {
            if !ids.is_empty() {
                res.notes.extend(emulator_place(&s, "saves", system, "0").await.err());
                let unknown = gs.iter().filter(|g| g.title_id.is_none());
                res.notes.extend(unknown.map(|g| format!("{}: could not read the game's id from {}, so its saves cannot be found.", g.title, g.file_name)));
            }
            let titles: Vec<(&str, Option<&str>)> = gs.iter().map(|g| (g.file_name.as_str(), g.title_id.as_deref())).collect();
            saves::group_by_title(&all, &titles)
        } else {
            // Discs played by themselves have saves of their own; they belong to the game of the playlist.
            let discs: Vec<(String, &str)> = gs
                .iter()
                .flat_map(|g| playlists::discs_of(Path::new(&g.path)).into_iter().map(|d| (d, g.file_name.as_str())))
                .filter_map(|(d, g)| Some((d.file_name()?.to_string_lossy().to_string(), g)))
                .collect();
            let roms: Vec<&str> = gs.iter().map(|g| g.file_name.as_str()).chain(discs.iter().map(|d| d.0.as_str())).collect();
            let (mut by_rom, rest) = saves::group_by_rom(&all, &roms);
            for (disc, game) in &discs {
                if let Some(files) = by_rom.remove(disc.as_str()) {
                    by_rom.entry(game).or_default().extend(files);
                }
            }
            (by_rom.into_iter().filter_map(|(k, v)| Some((gs.iter().find(|g| g.file_name == k)?.file_name.as_str(), v))).collect(), rest)
        };
        for files in by_rom.values() {
            root_used.extend(files.iter().filter(|r| saves::is_root_save(&r.path)).map(|r| r.path.clone()));
        }
        if ids.is_empty() {
            other.extend(rest.into_iter().filter(|r| !saves::is_root_save(&r.path)));
        }
        for g in gs {
            let _ = app.emit("save-progress", SaveProgress { done, total, title: g.title.clone() });
            done += 1;
            let files = by_rom.get(g.file_name.as_str()).cloned().unwrap_or_default();
            match backup_game(&state, &s, device, g, &files, "", &mut downloaded).await? {
                Kept::Nothing => res.empty += 1,
                Kept::Same(when) => {
                    res.unchanged += 1;
                    res.unchanged_since = res.unchanged_since.max(Some(when));
                }
                Kept::New(n, b) => {
                    res.saved += 1;
                    res.files += n;
                    res.bytes += b;
                }
            }
        }
    }
    if ids.is_empty() {
        other.extend(root.into_iter().filter(|r| !root_used.contains(&r.path)));
    }
    other.retain(|r| !r.path.ends_with(".cfg") && !r.path.ends_with(".part"));
    if !other.is_empty() {
        // Saves of games that are not in the library: keep them too, in one snapshot (if anything changed).
        // Each console has its own: "20261226-194500 device 4". Those without a device are from before 1.2.1.
        let root = state.data_dir.join("save-backups").join("_other");
        let own = format!(" device {device}");
        let latest = std::fs::read_dir(&root).ok().and_then(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir() && p.to_string_lossy().ends_with(&own)).max());
        let before = latest.and_then(|dir| {
            let at = dir.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
            Some(saves::Before { dir, at, hashes: None })
        });
        let (data, n) = saves::fetch(&s, &other, before.as_ref()).await?;
        downloaded += n;
        if !before.is_some_and(|b| saves::same_as(&b.dir, &data)) {
            let dir = root.join(format!("{}{own}", saves::chrono_like_stamp(db::now())));
            res.bytes += saves::write_snapshot(&dir, &data)?;
            saves::set_times(&dir, &other);
            res.other_files = data.len();
        }
    }
    log!(
        "backup of saves from {}: {} of {total} games saved ({} files, {} bytes), {} unchanged, {} without saves; {} other files; {downloaded} files downloaded, {:.1} s",
        s.base, res.saved, res.files, res.bytes, res.unchanged, res.empty, res.other_files, started.elapsed().as_secs_f32()
    );
    Ok(res)
}

#[tauri::command(async)]
fn list_save_backups(state: State<AppState>, game_id: i64) -> Res<Vec<SaveBackup>> {
    let mut rows: Vec<(SaveBackup, String, Vec<String>)> = {
        let conn = state.db.lock().unwrap();
        let mut st = conn
            .prepare(&format!(
                "SELECT b.id, b.created_at, COALESCE(d.name, ''), b.files, b.bytes, b.note, b.device_id, b.dir, b.hashes FROM save_backups b
                 LEFT JOIN devices d ON d.id = b.device_id WHERE b.game_id IN ({TWINS}) ORDER BY b.created_at DESC, b.id DESC"
            ))
            .map_err(err)?;
        let rows = st
            .query_map([game_id], |r| {
                let lines = |i: usize| -> rusqlite::Result<Vec<String>> { Ok(r.get::<_, String>(i)?.lines().map(String::from).collect()) };
                let b = SaveBackup {
                    id: r.get(0)?, created_at: r.get(1)?, device: r.get(2)?, files: lines(3)?, bytes: r.get(4)?, note: r.get(5)?, device_id: r.get(6)?,
                    same: vec![], changed: None, identical: false,
                };
                Ok((b, r.get(7)?, lines(8)?))
            })
            .map_err(err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?;
        rows
    };
    // Backups made before hashes were kept: read them once. A file that cannot be read is like no other.
    for (b, dir, hashes) in rows.iter_mut().filter(|(b, _, h)| h.len() != b.files.len()) {
        *hashes = b.files.iter().map(|f| std::fs::read(saves::local_path(Path::new(dir), f)).map_or("-".into(), |d| saves::hash(&d))).collect();
        if !hashes.iter().any(|h| h == "-") {
            let conn = state.db.lock().unwrap();
            conn.execute("UPDATE save_backups SET hashes=?1 WHERE id=?2", rusqlite::params![hashes.join("\n"), b.id]).map_err(err)?;
        }
    }
    let equal = |a: usize, b: usize| -> Vec<usize> {
        let other: HashMap<&String, &String> = rows[b].0.files.iter().zip(&rows[b].2).collect();
        let (b, _, hashes) = &rows[a];
        (0..b.files.len()).filter(|&i| hashes[i] != "-" && other.get(&b.files[i]) == Some(&&hashes[i])).collect()
    };
    let mut marks = Vec::new();
    for i in 0..rows.len() {
        let of = |j: &usize| rows[*j].0.device_id == rows[i].0.device_id;
        let n = rows[i].0.files.len();
        let same = (0..i).rev().find(of).map(|j| equal(i, j)).unwrap_or_default();
        let older = (i + 1..rows.len()).find(of).map(|j| (equal(i, j), rows[j].0.files.len()));
        let identical = older.as_ref().is_some_and(|(eq, m)| eq.len() == n && *m == n);
        marks.push((same, older.map(|(eq, _)| (0..n).filter(|k| !eq.contains(k)).collect()), identical));
    }
    Ok(rows
        .into_iter()
        .zip(marks)
        .map(|((b, _, _), (same, changed, identical))| SaveBackup { same, changed, identical, ..b })
        .collect())
}

/// What putting a snapshot on the connected console would do.
#[derive(Serialize)]
struct TransferView {
    #[serde(flatten)]
    plan: transfer::Plan,
    title: String,
    same_console: bool,
}

struct Transfer {
    plan: transfer::Plan,
    game: db::Game,
    same_console: bool,
    current: Vec<saves::Remote>,
}

async fn save_places(s: &hare::Session, kind: &str, system: &str, rom: &str) -> Res<transfer::Places> {
    let b = s
        .get_api("saveplace", &format!("{kind}/{system}/{}", saves::stem(rom)))
        .await?
        .ok_or("Update the Retro Library Companion app on the handheld: this version cannot receive saves from other consoles.")?;
    serde_json::from_slice(&b).map_err(err)
}

/// What ScummVM may call these games, as (file name, ids).
async fn scummvm_ids(data_dir: &Path, games: &[db::Game]) -> Res<Vec<(String, Vec<String>)>> {
    let cache = data_dir.join("scrape-cache");
    let games: Vec<(String, String, PathBuf)> = games.iter().map(|g| (g.file_name.clone(), g.title.clone(), PathBuf::from(&g.path))).collect();
    let look = move || {
        games
            .into_iter()
            .map(|(name, title, dir)| {
                let mut ids = scummvm::ids_of(&dir);
                ids.extend(scrape::scummvm_ids(&cache, &title));
                (name, ids)
            })
            .collect()
    };
    tauri::async_runtime::spawn_blocking(look).await.map_err(err)
}

/// Where the emulator of a `saves::by_id` system on the connected handheld keeps a game's saves or states,
/// or why that is not known.
async fn emulator_place(s: &hare::Session, kind: &str, system: &str, id: &str) -> Res<transfer::Place> {
    let (app, name) = saves::by_id(system).ok_or("unknown system")?;
    if !s.is_companion().await? {
        return Err(format!("{name} saves live in {app} on an Android handheld with the Retro Library Companion app."));
    }
    let p = save_places(s, kind, system, id).await?;
    let note = p.note.filter(|n| n != "unknown system");
    p.places.into_iter().find(|x| x.app == app).ok_or_else(|| {
        note.unwrap_or_else(|| format!("Update the Retro Library Companion app on the handheld: this version does not know {app}."))
    })
}

async fn prepare_transfer(state: &State<'_, AppState>, s: &hare::Session, device: i64, backup_id: i64, with_states: bool) -> Res<Transfer> {
    let (game_id, from, dir): (i64, Option<i64>, String) = state
        .db
        .lock()
        .unwrap()
        .query_row("SELECT game_id, device_id, dir FROM save_backups WHERE id=?1", [backup_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(err)?;
    let g = db::get_game(&state.db.lock().unwrap(), game_id).map_err(err)?;
    let system = g.system.clone().ok_or("No system set: pick one in the game panel")?;
    let mut files = Vec::new();
    for (path, local) in saves::walk(Path::new(&dir)) {
        let data = std::fs::read(&local).map_err(|e| format!("{}: {e}", local.display()))?;
        let mtime = std::fs::metadata(&local)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        files.push(transfer::Src { path, data, mtime });
    }
    if files.is_empty() {
        return Err(format!("The backup folder is empty or gone: {dir}"));
    }
    let same_console = from == Some(device);

    if system == scummvm::FOLDER {
        let place = emulator_place(s, "saves", &system, "0").await?;
        let all = saves::console_files(s, &system).await?;
        // The slots the backup writes to, and the game's others: all of that is backed up first.
        let everyone: Vec<db::Game> = db::list_games(&state.db.lock().unwrap()).map_err(err)?.into_iter().filter(|g| g.system.as_deref() == Some(scummvm::FOLDER)).collect();
        let owned = scummvm_ids(&state.data_dir, &everyone).await?;
        let (mut by, _) = scummvm::group(&all, &owned.iter().map(|(n, i)| (n.as_str(), i.clone())).collect::<Vec<_>>());
        let mut current = by.remove(g.file_name.as_str()).unwrap_or_default();
        current.extend(all.iter().filter(|r| files.iter().any(|f| f.path == r.path)).cloned());
        current.sort_by(|a, b| a.path.cmp(&b.path));
        current.dedup_by(|a, b| a.path == b.path);
        let paths: Vec<String> = current.iter().map(|f| f.path.clone()).collect();
        let plan = transfer::plan_folders(&files, &place, None, &paths, with_states);
        return Ok(Transfer { plan, game: g, same_console, current });
    }
    if saves::by_id(&system).is_some() {
        let id = files.iter().find_map(|f| saves::title_of(&f.path)).ok_or("This backup has no saves of this system.")?;
        let place = emulator_place(s, "saves", &system, &id).await?;
        let states = emulator_place(s, "states", &system, &id).await.ok();
        let mut current = saves::console_files(s, &system).await?;
        current.retain(|f| saves::title_of(&f.path).as_deref() == Some(id.as_str()));
        let paths: Vec<String> = current.iter().map(|f| f.path.clone()).collect();
        let plan = transfer::plan_folders(&files, &place, states.as_ref(), &paths, with_states);
        return Ok(Transfer { plan, game: g, same_console, current });
    }

    let roms: Vec<String> = games_in(s, &system).await?.into_iter().map(|(_, f)| f).collect();
    let found = transfer::find_rom(&roms, &g.file_name).map(String::from);
    let rom = found.clone().unwrap_or_else(|| g.file_name.clone());
    // Saves made before the discs became one game, unless this console still has the discs by themselves.
    let discs: Vec<String> = playlists::discs_of(Path::new(&g.path)).iter().filter_map(|d| Some(d.file_name()?.to_string_lossy().to_string())).collect();
    let mut notes = Vec::new();
    if !discs.is_empty() && (rom == g.file_name && found.is_some() || !discs.iter().any(|d| roms.contains(d))) {
        (files, notes) = transfer::as_one_game(files, &discs, &rom);
    }

    let root = saves::root_saves(s).await?;
    let mut all = saves::console_files(s, &system).await?;
    let in_folder = all.iter().any(|f| f.path.starts_with("saves/"));
    all.extend(root.iter().cloned());
    let current = saves::files_for(&all, &rom);

    let target = if !same_console && s.is_companion().await? {
        transfer::Target::Companion {
            saves: save_places(s, "saves", &system, &rom).await?,
            states: save_places(s, "states", &system, &rom).await?,
        }
    } else {
        let per_system = match current.iter().find(|f| f.path.starts_with("saves/")) {
            Some(f) => !saves::is_root_save(&f.path),
            None if root.iter().any(|f| f.path.ends_with(".srm")) => false,
            None if in_folder => true,
            None => match s.list("saves").await {
                Ok(l) => l.iter().any(|e| e.dir),
                Err(e) if e.contains("not found") => false,
                Err(e) => return Err(e),
            },
        };
        transfer::Target::TortOs { per_system }
    };
    let gba = if system == transfer::GBA && !same_console {
        std::fs::read(&g.path).map_or(transfer::GbaKind::Unknown, |b| transfer::gba_kind(&b))
    } else {
        transfer::GbaKind::Unknown
    };
    let paths: Vec<String> = current.iter().map(|f| f.path.clone()).collect();
    let input = transfer::Input { system: &system, files: &files, rom: &rom, target: &target, current: &paths, same_console, with_states, gba };
    let mut plan = transfer::plan(&input)?;
    plan.notes.extend(notes);
    if found.is_none() {
        plan.notes.insert(0, "This game is not on the console yet. The save will work once the game is there under the same file name.".into());
    } else if rom != g.file_name && !same_console {
        plan.notes.insert(0, format!("On the console this game is called {rom}."));
    }
    Ok(Transfer { plan, game: g, same_console, current })
}

#[tauri::command]
async fn plan_transfer(state: State<'_, AppState>, backup_id: i64, with_states: bool) -> Res<TransferView> {
    let (device, s) = session(&state).await?;
    let t = prepare_transfer(&state, &s, device, backup_id, with_states).await?;
    Ok(TransferView { plan: t.plan, title: t.game.title, same_console: t.same_console })
}

/// Put a snapshot on the connected console as shown by `plan_transfer`: `writes` and `remove`
/// are what the user agreed to. What is there now is backed up first.
#[tauri::command]
async fn apply_transfer(state: State<'_, AppState>, backup_id: i64, with_states: bool, writes: Vec<String>, remove: Vec<String>) -> Res<usize> {
    let (device, s) = session(&state).await?;
    let t = prepare_transfer(&state, &s, device, backup_id, with_states).await?;
    if t.plan.writes.iter().map(|w| &w.shown).ne(writes.iter()) || t.plan.remove != remove {
        return Err("The saves on the console have changed since the list was shown. Try again.".into());
    }
    let kept = backup_game(&state, &s, device, &t.game, &t.current, "before restore", &mut 0).await?;
    if matches!(kept, Kept::Nothing) && !t.current.is_empty() {
        return Err("Could not back up what is on the console now, so nothing was changed.".into());
    }
    let mut made = std::collections::HashSet::new();
    for w in &t.plan.writes {
        let parent = w.to.rsplit_once('/').map(|(p, _)| p.to_string()).unwrap_or_default();
        let mut acc = String::new();
        for part in parent.split('/') {
            acc = if acc.is_empty() { part.to_string() } else { format!("{acc}/{part}") };
            if acc.contains('/') && made.insert(acc.clone()) {
                s.mkdir(&acc).await?;
            }
        }
        s.put_bytes(&w.to, w.data.clone()).await?;
    }
    for r in &t.plan.remove {
        s.delete(r).await?;
    }
    Ok(t.plan.writes.len())
}

#[tauri::command]
fn delete_save_backup(state: State<AppState>, backup_id: i64) -> Res<()> {
    let conn = state.db.lock().unwrap();
    let dir: String = conn.query_row("SELECT dir FROM save_backups WHERE id=?1", [backup_id], |r| r.get(0)).map_err(err)?;
    let root = state.data_dir.join("save-backups");
    if Path::new(&dir).starts_with(&root) {
        let _ = std::fs::remove_dir_all(&dir);
    }
    conn.execute("DELETE FROM save_backups WHERE id=?1", [backup_id]).map_err(err)?;
    Ok(())
}

#[tauri::command]
fn save_backup_dir(state: State<AppState>, backup_id: i64) -> Res<String> {
    state.db.lock().unwrap().query_row("SELECT dir FROM save_backups WHERE id=?1", [backup_id], |r| r.get(0)).map_err(err)
}

/// Search the libretro catalogs of a system, for picking a cover by hand.
#[tauri::command]
async fn catalog_search(state: State<'_, AppState>, system: String, query: String) -> Res<Vec<scrape::CatalogHit>> {
    let cache = state.data_dir.join("scrape-cache");
    std::fs::create_dir_all(&cache).map_err(err)?;
    let client = scrape::client();
    let mut hits = Vec::new();
    let remotes = scrape::catalogs(&system);
    if remotes.is_empty() {
        return Err(format!("No libretro catalog for system \"{system}\""));
    }
    for remote in remotes {
        let names = scrape::cover_index(&client, &cache, remote).await?;
        hits.extend(scrape::search(remote, &names, &query, 120 - hits.len().min(120)));
    }
    Ok(hits)
}

/// Use a catalog entry's cover (and its metadata, if libretro has any) for these games.
#[tauri::command]
async fn apply_catalog_cover(state: State<'_, AppState>, ids: Vec<i64>, remote: String, name: String) -> Res<()> {
    let client = scrape::client();
    let png = scrape::download_cover(&client, &remote, &name).await?;
    let cache = state.data_dir.join("scrape-cache");
    let meta = scrape::meta_index(&client, &cache, &remote).await.remove(&name).unwrap_or_default();
    let dir = state.data_dir.join("covers");
    std::fs::create_dir_all(&dir).map_err(err)?;
    let conn = state.db.lock().unwrap();
    for id in ids {
        let dst = dir.join(format!("{id}-{}.png", db::now()));
        std::fs::write(&dst, &png).map_err(err)?;
        conn.execute(
            "UPDATE games SET cover=?2,
               genre=COALESCE(?3, genre), developer=COALESCE(?4, developer), publisher=COALESCE(?5, publisher),
               year=COALESCE(?6, year), players=COALESCE(?7, players), description=COALESCE(?8, description),
               scraped_at=?9 WHERE id=?1",
            rusqlite::params![id, dst.to_string_lossy(), meta.genre, meta.developer, meta.publisher, meta.year,
                meta.players, meta.description, db::now()],
        )
        .map_err(err)?;
    }
    Ok(())
}

#[tauri::command]
async fn import_stats(state: State<'_, AppState>) -> Res<stats::StatsResult> {
    let (_, s) = session(&state).await?;
    let db_bytes = s
        .download("states/library.db")
        .await?
        .ok_or("No play stats on this console (only TortOS keeps them)")?;
    let wal = s.download("states/library.db-wal").await?;
    let dir = state.data_dir.join("console-db");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(err)?;
    std::fs::write(dir.join("library.db"), db_bytes).map_err(err)?;
    if let Some(w) = wal {
        std::fs::write(dir.join("library.db-wal"), w).map_err(err)?;
    }
    let mut conn = state.db.lock().unwrap();
    stats::import(&mut conn, &dir.join("library.db"))
}

// ---------- app ----------

fn mime_for(path: &str) -> &'static str {
    let p = path.to_lowercase();
    if p.ends_with(".png") {
        "image/png"
    } else if p.ends_with(".webp") {
        "image/webp"
    } else if p.ends_with(".gif") {
        "image/gif"
    } else if p.ends_with(".bmp") {
        "image/bmp"
    } else {
        "image/jpeg"
    }
}

/// A picture from a save backup: the backup's id and the file's position in its list.
/// Only files the backup lists, and only inside save-backups.
fn backup_picture(state: &AppState, path: &str) -> Option<(String, Vec<u8>)> {
    let (id, index) = path.trim_matches('/').split_once('/')?;
    let (dir, files): (String, String) = state
        .db
        .lock()
        .unwrap()
        .query_row("SELECT dir, files FROM save_backups WHERE id=?1", [id.parse::<i64>().ok()?], |r| Ok((r.get(0)?, r.get(1)?)))
        .ok()?;
    let name = files.lines().nth(index.parse().ok()?)?;
    if !matches!(name.rsplit('.').next(), Some("bmp" | "png" | "jpg")) {
        return None;
    }
    let root = state.data_dir.join("save-backups").canonicalize().ok()?;
    let file = saves::local_path(Path::new(&dir), name).canonicalize().ok()?;
    if !file.starts_with(&root) {
        return None;
    }
    Some((name.to_string(), std::fs::read(file).ok()?))
}

/// A hidden window that starts maximized keeps its normal size until it is shown, so the page
/// was painted small and the first frames showed that. `presize` gives it the maximized bounds
/// while it is still hidden; `set_normal` then puts back the size it restores to, which Windows
/// takes from those bounds when the window is shown.
#[cfg(windows)]
mod start_size {
    use std::ffi::c_void;

    #[repr(C)]
    struct Placement {
        length: u32,
        flags: u32,
        show_cmd: u32,
        min: [i32; 2],
        max: [i32; 2],
        normal: [i32; 4],
    }

    #[link(name = "user32")]
    extern "system" {
        fn SetWindowPos(hwnd: *mut c_void, after: *mut c_void, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32;
        fn GetWindowPlacement(hwnd: *mut c_void, p: *mut Placement) -> i32;
        fn SetWindowPlacement(hwnd: *mut c_void, p: *const Placement) -> i32;
        fn GetDpiForWindow(hwnd: *mut c_void) -> u32;
        fn GetSystemMetricsForDpi(index: i32, dpi: u32) -> i32;
    }
    const SM_CXSIZEFRAME: i32 = 32;
    const SM_CXPADDEDBORDER: i32 = 92;
    const SWP_NOZORDER_NOACTIVATE: u32 = 0x0004 | 0x0010;
    const SW_SHOWMAXIMIZED: u32 = 3;

    /// Returns the normal bounds (left, top, right, bottom) in workspace coordinates.
    pub fn presize(win: &tauri::WebviewWindow) -> Option<[i32; 4]> {
        let hwnd = win.hwnd().ok()?;
        let monitor = win.current_monitor().ok()??;
        let (pos, size) = (win.outer_position().ok()?, win.outer_size().ok()?);
        let area = monitor.work_area();
        let (x, y) = (pos.x - (area.position.x - monitor.position().x), pos.y - (area.position.y - monitor.position().y));
        // SAFETY: plain calls on our own live window.
        unsafe {
            let dpi = GetDpiForWindow(hwnd.0);
            let edge = GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
            SetWindowPos(
                hwnd.0,
                std::ptr::null_mut(),
                area.position.x - edge,
                area.position.y - edge,
                area.size.width as i32 + 2 * edge,
                area.size.height as i32 + 2 * edge,
                SWP_NOZORDER_NOACTIVATE,
            );
        }
        Some([x, y, x + size.width as i32, y + size.height as i32])
    }

    pub fn set_normal(win: &tauri::WebviewWindow, normal: [i32; 4]) {
        let Ok(hwnd) = win.hwnd() else { return };
        // SAFETY: `p` is a valid WINDOWPLACEMENT with its length set; the window is ours.
        unsafe {
            let mut p: Placement = std::mem::zeroed();
            p.length = std::mem::size_of::<Placement>() as u32;
            if GetWindowPlacement(hwnd.0, &mut p) != 0 && p.show_cmd == SW_SHOWMAXIMIZED {
                p.normal = normal;
                SetWindowPlacement(hwnd.0, &p);
            }
        }
    }
}

/// Set until the window has been shown; holds the normal bounds to put back.
struct NotShownYet(Mutex<Option<Option<[i32; 4]>>>);

/// The page calls this once it has painted. Only the first call does anything.
#[tauri::command]
fn show_main(app: AppHandle, start: State<NotShownYet>) -> Res<()> {
    let Some(normal) = start.0.lock().unwrap().take() else { return Ok(()) };
    let win = app.get_webview_window("main").ok_or("no window")?;
    win.show().map_err(err)?;
    #[cfg(windows)]
    if let Some(normal) = normal {
        let w = win.clone();
        win.run_on_main_thread(move || start_size::set_normal(&w, normal)).map_err(err)?;
    }
    #[cfg(not(windows))]
    let _ = normal;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        // cover://localhost/<game id>  (http://cover.localhost/<id> on Windows)
        .register_uri_scheme_protocol("cover", |ctx, req| {
            let id: i64 = req.uri().path().trim_matches('/').split('?').next().unwrap_or("").parse().unwrap_or(-1);
            let state = ctx.app_handle().state::<AppState>();
            let cover: Option<String> = state
                .db
                .lock()
                .unwrap()
                .query_row("SELECT cover FROM games WHERE id=?1", [id], |r| r.get(0))
                .ok()
                .flatten();
            let resp = tauri::http::Response::builder();
            match cover.and_then(|c| std::fs::read(&c).ok().map(|b| (c, b))) {
                Some((c, bytes)) => resp
                    .header("Content-Type", mime_for(&c))
                    .header("Cache-Control", "max-age=3600")
                    // Lets the page read the pixels to measure how faded a cover is.
                    .header("Access-Control-Allow-Origin", "*")
                    .body(bytes)
                    .unwrap(),
                None => resp.status(404).body(Vec::new()).unwrap(),
            }
        })
        // saveshot://localhost/<backup id>/<file index>: save-state previews
        .register_uri_scheme_protocol("saveshot", |ctx, req| {
            let resp = tauri::http::Response::builder();
            match backup_picture(&ctx.app_handle().state::<AppState>(), req.uri().path()) {
                Some((name, bytes)) => resp.header("Content-Type", mime_for(&name)).body(bytes).unwrap(),
                None => resp.status(404).body(Vec::new()).unwrap(),
            }
        })
        // The console's page does not keep the app running.
        .on_window_event(|win, event| {
            if win.label() == "main" && matches!(event, tauri::WindowEvent::Destroyed) {
                if let Some(page) = win.app_handle().get_webview_window(page_window::LABEL) {
                    let _ = page.destroy();
                }
            }
        })
        .setup(|app| {
            let data_dir = pick_data_dir(app.handle())?;
            let updated = std::env::args().any(|a| a == updates::UPDATED_ARG);
            match instance::claim_after(&data_dir, std::time::Duration::from_secs(if updated { 20 } else { 0 })) {
                Ok(claim) => app.manage(claim),
                Err(pid) => {
                    instance::show_window_of(pid);
                    std::process::exit(0);
                }
            };
            applog::init(&data_dir);
            log!("---- Retro Library {} started, library in {}", app.package_info().version, data_dir.display());
            app.manage(AppState::open(data_dir).inspect_err(|e| log!("cannot open the library: {e}"))?);
            // The window starts hidden so the UI can paint before it appears; the page shows it.
            // Safety net in case the page fails to load.
            if let Some(win) = app.get_webview_window("main") {
                #[cfg(windows)]
                let normal = start_size::presize(&win);
                #[cfg(not(windows))]
                let normal = { let _ = win; None };
                app.manage(NotShownYet(Mutex::new(Some(normal))));
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(4));
                    let _ = show_main(handle.clone(), handle.state());
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            show_main,
            check_update,
            install_update,
            get_settings,
            set_setting,
            scan_library,
            combine_discs,
            split_discs,
            list_roots,
            add_root,
            remove_root,
            list_devices,
            save_device,
            delete_device,
            set_on_device,
            list_games,
            update_game,
            set_game_tags,
            list_tags,
            set_cover,
            console_connect,
            console_disconnect,
            console_refresh,
            console_check,
            find_consoles,
            open_console_page,
            console_apps,
            console_app_icon,
            import_console_apps,
            send_to_console,
            send_size,
            console_only,
            console_only_saved,
            folder_info,
            download_from_console,
            cancel_download,
            import_stats,
            scrape_games,
            get_screenscraper,
            set_screenscraper,
            download_manuals,
            open_manual,
            find_walkthrough,
            attach_walkthrough,
            open_walkthrough,
            remove_walkthrough,
            catalog_search,
            apply_catalog_cover,
            backup_saves,
            remove_from_console,
            list_save_backups,
            plan_transfer,
            apply_transfer,
            delete_save_backup,
            save_backup_dir,
            log_shown,
            log_path,
            log_report,
            join_plan,
            join_tracks,
            cancel_join,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
