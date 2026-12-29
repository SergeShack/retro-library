//! Helpers for tests: temporary folders, an app on a temporary library, and a console made of a
//! temporary folder behind a small HTTP server. Nothing here can reach a real library or console.

use crate::{db, instance, AppState};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};
use tauri::{Manager, State};

/// A new folder under the system's temporary one, deleted on drop.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("retrolibrary-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
    pub fn path(&self) -> &Path {
        &self.0
    }
    pub fn put(&self, rel: &str, data: impl AsRef<[u8]>) -> PathBuf {
        let p = self.0.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, data).unwrap();
        p
    }
    pub fn read(&self, rel: &str) -> Vec<u8> {
        std::fs::read(self.0.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}; there is {:?}", self.files()))
    }
    /// Every file, with forward slashes, sorted.
    pub fn files(&self) -> Vec<String> {
        crate::saves::walk(&self.0).into_iter().map(|(rel, _)| rel).collect()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The app's commands on an empty library in a temporary folder.
pub struct TestApp {
    pub app: tauri::App<MockRuntime>,
    pub data: TempDir,
}

impl TestApp {
    pub fn new() -> Self {
        let data = TempDir::new();
        let dir = instance::data_dir(Some(data.path().into()), None, || unreachable!()).unwrap();
        assert!(dir.starts_with(std::env::temp_dir()), "tests must not open {}", dir.display());
        let app = mock_builder().build(mock_context(noop_assets())).unwrap();
        app.manage(AppState::open(dir).unwrap());
        TestApp { app, data }
    }
    pub fn state(&self) -> State<'_, AppState> {
        self.app.state()
    }
    pub fn handle(&self) -> tauri::AppHandle<MockRuntime> {
        self.app.handle().clone()
    }
    pub fn game(&self, file_name: &str) -> db::Game {
        let all = db::list_games(&self.state().db.lock().unwrap()).unwrap();
        let names: Vec<String> = all.iter().map(|g| g.file_name.clone()).collect();
        all.into_iter().find(|g| g.file_name == file_name).unwrap_or_else(|| panic!("no {file_name} in {names:?}"))
    }
}

impl Drop for TestApp {
    fn drop(&mut self) {
        // Let go of the database file, or Windows will not delete the folder.
        *self.state().db.lock().unwrap() = rusqlite::Connection::open_in_memory().unwrap();
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    TortOs,
    /// Retro Library Companion on a handheld with RetroArch (VBA Next), GBA DS and one Android game.
    Companion,
    /// A companion from before it could receive saves of other consoles, or list a whole system.
    OldCompanion,
}

pub const PIN: &str = "1234";
pub const ICON: &[u8] = b"\x89PNG icon";

/// "Over The Hare" as TortOS and the companion serve it, on a free local port.
pub struct Console {
    pub card: Arc<TempDir>,
    pub host: String,
    /// Every request as "METHOD api path".
    pub log: Arc<Mutex<Vec<String>>>,
    /// Set when Over The Hare was closed and opened again: earlier sessions are not known any more.
    pub reopened: Arc<AtomicBool>,
}

impl Console {
    pub fn start(kind: Kind) -> Self {
        let card = Arc::new(TempDir::new());
        std::fs::create_dir_all(card.path().join("roms")).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = listener.local_addr().unwrap().to_string();
        let log: Arc<Mutex<Vec<String>>> = Default::default();
        let reopened: Arc<AtomicBool> = Default::default();
        let (c, l, again) = (card.clone(), log.clone(), reopened.clone());
        std::thread::spawn(move || {
            for s in listener.incoming().flatten() {
                let (c, l, again) = (c.clone(), l.clone(), again.clone());
                std::thread::spawn(move || serve(s, kind, &c, &l, &again));
            }
        });
        Console { card, host, log, reopened }
    }
    pub fn put(&self, rel: &str, data: impl AsRef<[u8]>) {
        self.card.put(rel, data);
    }
    /// Uploads, new folders and deletions so far.
    pub fn changes(&self) -> usize {
        self.log.lock().unwrap().iter().filter(|l| !l.starts_with("GET") && !l.contains("auth")).count()
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        // The server thread keeps its own handle until the process ends.
        let _ = std::fs::remove_dir_all(self.card.path());
    }
}

fn serve(stream: TcpStream, kind: Kind, card: &TempDir, log: &Mutex<Vec<String>>, reopened: &AtomicBool) -> Option<()> {
    let mut out = stream.try_clone().ok()?;
    let mut inp = BufReader::new(stream);
    let mut line = String::new();
    inp.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next()?.to_string(), parts.next()?.to_string());
    let mut headers = HashMap::new();
    loop {
        let mut h = String::new();
        inp.read_line(&mut h).ok()?;
        let Some((k, v)) = h.trim_end().split_once(':') else { break };
        headers.insert(k.to_lowercase(), v.trim().to_string());
    }
    let (api, query) = target.split_once('?').unwrap_or((&target, ""));
    let p = percent_encoding::percent_decode_str(query.strip_prefix("p=").unwrap_or("")).decode_utf8().ok()?.to_string();
    let length = headers.get("content-length").and_then(|v| v.parse().ok());
    let mut body = vec![0; length.unwrap_or(0)];
    inp.read_exact(&mut body).ok()?;
    log.lock().unwrap().push(format!("{method} {} {p}", api.trim_start_matches("/api/")));

    let authed = headers.get("cookie").is_some_and(|c| c.contains("hare=t0ken")) && !reopened.load(Ordering::Relaxed);
    let (code, reply) = if api == "/api/auth" {
        if body == PIN.as_bytes() { (200, vec![]) } else { (403, vec![]) }
    } else if api == "/" && kind == Kind::TortOs {
        (200, b"<!doctype html>".to_vec())
    } else if !authed {
        (401, vec![])
    } else if method != "GET" && length.is_none() {
        (411, vec![])
    } else {
        answer(&method, api, &p, body, kind, card)
    };
    let cookie = if api == "/api/auth" && code == 200 { "Set-Cookie: hare=t0ken; Path=/\r\n" } else { "" };
    write!(out, "HTTP/1.1 {code} X\r\n{cookie}Content-Length: {}\r\nConnection: close\r\n\r\n", reply.len()).ok()?;
    out.write_all(&reply).ok()
}

fn answer(method: &str, api: &str, p: &str, body: Vec<u8>, kind: Kind, card: &TempDir) -> (u16, Vec<u8>) {
    let json = |v: serde_json::Value| (200, v.to_string().into_bytes());
    let companion = kind != Kind::TortOs;
    if companion && api == "/api/info" {
        return json(serde_json::json!({"kind": "retrolibrary-companion", "version": "test", "apps": true}));
    }
    if companion && api == "/api/apps" {
        return json(serde_json::json!([
            {"package": "com.game", "label": "Pocket Game", "game": true, "version": "1.0"},
            {"package": "com.mail", "label": "Mail", "game": false, "version": "2.0"}]));
    }
    if companion && api == "/api/appicon" {
        return if p == "com.game" { (200, ICON.to_vec()) } else { (404, vec![]) };
    }
    if kind == Kind::Companion && api == "/api/saveplace" {
        let [what, system, stem] = p.split('/').collect::<Vec<_>>()[..] else { return (400, vec![]) };
        let place = |name: String, app: &str, dest: &str| {
            let size = std::fs::metadata(card.path().join(format!("{what}/{system}/{name}"))).map(|m| m.len());
            serde_json::json!({"dest": format!("/sd/{dest}/{name}"), "name": name, "app": app, "exists": size.is_ok(), "size": size.unwrap_or(0)})
        };
        if system == "ScummVM" {
            let there = what == "saves" && card.path().join("saves/ScummVM").is_dir();
            let place = serde_json::json!({"name": stem, "app": "ScummVM", "dest": "/sd/Games/ScummVMsaves"});
            return json(if there { serde_json::json!({"places": [place], "note": null}) } else { serde_json::json!({"places": [], "note": "Choose a Save Path in ScummVM"}) });
        }
        if system == "PSP" {
            let dest = if what == "saves" { "/sd/PSP/SAVEDATA".to_string() } else { format!("/sd/PSP/PPSSPP_STATE/{stem}") };
            return json(serde_json::json!({"places": [{"name": stem, "app": "PPSSPP", "dest": dest}], "note": null}));
        }
        if system == "3DS" {
            let dest = if what == "saves" { format!("/sd/Azahar/title/{stem}/data") } else { format!("/sd/Azahar/states/{stem}") };
            return json(serde_json::json!({"places": [{"name": stem, "app": "Azahar", "dest": dest}], "note": null}));
        }
        let mut places = vec![place(format!("{stem}.{}", if what == "states" { "state" } else { "srm" }), "RetroArch", &format!("RetroArch/{what}/VBA Next"))];
        if what == "saves" && system == "Game Boy Advance" {
            places.push(place(format!("{stem}.sav"), "GBA DS", "Games/gba"));
        }
        return json(serde_json::json!({"places": places, "note": null}));
    }
    if kind == Kind::Companion && api == "/api/tree" {
        let system = p.strip_prefix("roms/").unwrap_or_default();
        let files: Vec<_> = crate::saves::walk(&card.path().join(p))
            .into_iter()
            .filter(|(rel, _)| rel.matches('/').count() <= 3)
            .map(|(rel, f)| serde_json::json!({"path": format!("{system}/{rel}"), "size": f.metadata().unwrap().len(), "mtime": 1_700_000_000}))
            .collect();
        return json(serde_json::json!({"files": files, "unread": []}));
    }
    // Told only by the consoles a test gives an answer for.
    if let "/api/space" | "/api/update" = api {
        return std::fs::read(card.path().join(format!("{}.json", &api[5..]))).map_or((404, vec![]), |b| (200, b));
    }
    if p.split('/').any(|x| x == "..") || !["roms", "saves", "states", "bios"].contains(&p.split('/').next().unwrap_or("")) {
        return (400, vec![]);
    }
    let f = card.path().join(p);
    match (method, api) {
        ("GET", "/api/list") => {
            let Ok(rd) = std::fs::read_dir(&f) else { return (404, vec![]) };
            let mut entries: Vec<_> = rd.flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).collect();
            entries.sort_by_key(|e| e.file_name());
            let entries: Vec<_> = entries
                .iter()
                .map(|e| {
                    let (name, m) = (e.file_name().to_string_lossy().to_string(), e.metadata().unwrap());
                    // TortOS tells no times.
                    let mtime = m.modified().ok().filter(|_| companion).and_then(|t| Some(t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs()));
                    serde_json::json!({"name": name, "path": format!("{p}/{name}"), "dir": m.is_dir(), "size": m.len(), "mtime": mtime.unwrap_or(0)})
                })
                .collect();
            json(serde_json::json!({"path": p, "entries": entries}))
        }
        ("GET", "/api/file") => std::fs::read(&f).map_or((404, vec![]), |b| (200, b)),
        ("PUT", "/api/file") if f.parent().unwrap().is_dir() => (std::fs::write(&f, body).map_or(500, |_| 200), vec![]),
        ("PUT", "/api/file") => (404, vec![]),
        ("POST", "/api/mkdir") if f.is_dir() => (409, vec![]),
        ("POST", "/api/mkdir") => (std::fs::create_dir_all(&f).map_or(500, |_| 200), vec![]),
        ("POST", "/api/delete") if !f.exists() => (404, vec![]),
        ("POST", "/api/delete") => {
            let r = if f.is_dir() { std::fs::remove_dir(&f) } else { std::fs::remove_file(&f) };
            (r.map_or(409, |_| 200), vec![])
        }
        _ => (404, vec![]),
    }
}
