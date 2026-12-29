//! SQLite storage: games, tags, settings and play sessions imported from TortOS.

use crate::space::Space;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS settings(
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS games(
    id           INTEGER PRIMARY KEY,
    path         TEXT NOT NULL UNIQUE,
    file_name    TEXT NOT NULL,
    title        TEXT NOT NULL,
    system       TEXT,
    size         INTEGER NOT NULL DEFAULT 0,
    rating       INTEGER NOT NULL DEFAULT 0,
    status       TEXT NOT NULL DEFAULT 'not_played',
    notes        TEXT NOT NULL DEFAULT '',
    cover        TEXT,
    missing      INTEGER NOT NULL DEFAULT 0,
    on_console   INTEGER NOT NULL DEFAULT 0,
    last_sent_at INTEGER,
    added_at     INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS games_system ON games(system);
CREATE TABLE IF NOT EXISTS tags(
    id   INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE
);
CREATE TABLE IF NOT EXISTS game_tags(
    game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    tag_id  INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    PRIMARY KEY(game_id, tag_id)
);
CREATE TABLE IF NOT EXISTS play_sessions(
    key        TEXT PRIMARY KEY,
    game_id    INTEGER REFERENCES games(id) ON DELETE SET NULL,
    tag        TEXT NOT NULL,
    rom        TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    seconds    INTEGER NOT NULL,
    state      TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS play_sessions_game ON play_sessions(game_id);
"#;

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;")?;
    conn.execute_batch(SCHEMA)?;
    migrate(&conn)?;
    Ok(conn)
}

fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if v < 1 {
        // v1: scraped metadata.
        conn.execute_batch(
            "ALTER TABLE games ADD COLUMN genre TEXT;
             ALTER TABLE games ADD COLUMN developer TEXT;
             ALTER TABLE games ADD COLUMN publisher TEXT;
             ALTER TABLE games ADD COLUMN year TEXT;
             ALTER TABLE games ADD COLUMN players TEXT;
             ALTER TABLE games ADD COLUMN description TEXT;
             ALTER TABLE games ADD COLUMN scraped_at INTEGER;
             PRAGMA user_version = 1;",
        )?;
    }
    if v < 2 {
        // v2: several library folders; consoles and which games sit on which.
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS roots(
                 id   INTEGER PRIMARY KEY,
                 path TEXT NOT NULL UNIQUE
             );
             CREATE TABLE IF NOT EXISTS devices(
                 id   INTEGER PRIMARY KEY,
                 name TEXT NOT NULL,
                 kind TEXT NOT NULL DEFAULT 'other',
                 host TEXT NOT NULL DEFAULT ''
             );
             CREATE TABLE IF NOT EXISTS game_devices(
                 game_id   INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
                 device_id INTEGER NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
                 PRIMARY KEY(game_id, device_id)
             );
             INSERT OR IGNORE INTO roots(path) SELECT value FROM settings WHERE key='rom_root' AND value<>'';
             DELETE FROM settings WHERE key='rom_root';",
        )?;
        let had_console: i64 = conn.query_row("SELECT COUNT(*) FROM games WHERE on_console=1", [], |r| r.get(0))?;
        let host = get_setting(conn, "console_host")?;
        if had_console > 0 || host.is_some() {
            conn.execute(
                "INSERT INTO devices(name, kind, host) VALUES('TortOS', 'tortos', ?1)",
                [host.unwrap_or_default()],
            )?;
            let id = conn.last_insert_rowid();
            conn.execute("INSERT INTO game_devices SELECT id, ?1 FROM games WHERE on_console=1", [id])?;
        }
        conn.execute_batch("UPDATE games SET on_console=0; PRAGMA user_version = 2;")?;
    }
    if v < 3 {
        // v3: titles made from "Game (USA)_mixed.cue" carried a stray "mixed".
        conn.execute_batch(
            "UPDATE games SET title=rtrim(substr(title, 1, length(title) - 6))
               WHERE title LIKE '% mixed' AND lower(file_name) LIKE '%!_mixed.%' ESCAPE '!';
             PRAGMA user_version = 3;",
        )?;
    }
    if v < 4 {
        // Save backups pulled from a console: one row per game per snapshot.
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS save_backups (
               id         INTEGER PRIMARY KEY,
               game_id    INTEGER,
               device_id  INTEGER,
               created_at INTEGER NOT NULL,
               dir        TEXT NOT NULL,
               files      TEXT NOT NULL,
               bytes      INTEGER NOT NULL,
               note       TEXT NOT NULL DEFAULT ''
             );
             CREATE INDEX IF NOT EXISTS save_backups_game ON save_backups(game_id, created_at);
             PRAGMA user_version = 4;",
        )?;
    }
    if v < 5 {
        // Nintendo 3DS: the title id in the file (saves go by it), and whether the file is encrypted.
        conn.execute_batch(
            "ALTER TABLE games ADD COLUMN title_id TEXT;
             ALTER TABLE games ADD COLUMN encrypted INTEGER NOT NULL DEFAULT 0;
             PRAGMA user_version = 5;",
        )?;
    }
    if v < 6 {
        // A hash per file of a backup, in the order of `files`: tells what changed without reading it all again.
        conn.execute_batch("ALTER TABLE save_backups ADD COLUMN hashes TEXT NOT NULL DEFAULT ''; PRAGMA user_version = 6;")?;
    }
    if v < 7 {
        // The game's manual (a PDF on disk).
        conn.execute_batch("ALTER TABLE games ADD COLUMN manual TEXT; PRAGMA user_version = 7;")?;
    }
    if v < 8 {
        // The .m3u playlists the app made, as it wrote them.
        conn.execute_batch("CREATE TABLE IF NOT EXISTS playlists(path TEXT PRIMARY KEY, text TEXT NOT NULL); PRAGMA user_version = 8;")?;
    }
    if v < 9 {
        // Playlists of discs the user put together: a scan leaves them as they are.
        // And how many discs a playlist has; those of other origin are counted by the next scan.
        conn.execute_batch(
            "ALTER TABLE playlists ADD COLUMN by_hand INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE games ADD COLUMN discs INTEGER NOT NULL DEFAULT 0;
             UPDATE games SET discs=length(p.text) - length(replace(p.text, char(10), '')) FROM playlists p WHERE p.path=games.path;
             PRAGMA user_version = 9;",
        )?;
    }
    if v < 10 {
        // A console has one address on Wi-Fi and another on the USB cable.
        conn.execute_batch(
            "ALTER TABLE devices ADD COLUMN usb_host TEXT NOT NULL DEFAULT '';
             UPDATE devices SET usb_host=host, host='' WHERE host IN ('10.42.0.1', '10.55.0.2');
             PRAGMA user_version = 10;",
        )?;
    }
    if v < 11 {
        // One handheld can start TortOS or Android, each with games of its own at the same address.
        conn.execute_batch("ALTER TABLE devices ADD COLUMN os TEXT NOT NULL DEFAULT ''; PRAGMA user_version = 11;")?;
    }
    if v < 12 {
        // The user's own walkthrough of the game (a PDF or text file on disk).
        conn.execute_batch("ALTER TABLE games ADD COLUMN walkthrough TEXT; PRAGMA user_version = 12;")?;
    }
    if v < 13 {
        // Room on the console when it was last connected, as JSON (space.rs).
        conn.execute_batch("ALTER TABLE devices ADD COLUMN space TEXT NOT NULL DEFAULT ''; PRAGMA user_version = 13;")?;
    }
    Ok(())
}

/// Several entries turn out to be one game: `id` gets what the others have, and they go.
pub fn merge_games(conn: &Connection, id: i64, others: &[i64]) -> rusqlite::Result<()> {
    for o in others {
        for table in ["game_tags", "game_devices", "play_sessions", "save_backups"] {
            conn.execute(&format!("UPDATE OR IGNORE {table} SET game_id=?1 WHERE game_id=?2"), [id, *o])?;
        }
        conn.execute(
            "UPDATE games SET
               rating=max(games.rating, o.rating),
               status=CASE WHEN games.status='not_played' THEN o.status ELSE games.status END,
               notes=CASE WHEN o.notes='' OR o.notes=games.notes THEN games.notes WHEN games.notes='' THEN o.notes ELSE games.notes || char(10) || o.notes END,
               cover=COALESCE(games.cover, o.cover), manual=COALESCE(games.manual, o.manual), walkthrough=COALESCE(games.walkthrough, o.walkthrough),
               genre=COALESCE(games.genre, o.genre), developer=COALESCE(games.developer, o.developer), publisher=COALESCE(games.publisher, o.publisher),
               year=COALESCE(games.year, o.year), players=COALESCE(games.players, o.players), description=COALESCE(games.description, o.description),
               scraped_at=COALESCE(games.scraped_at, o.scraped_at)
             FROM games AS o WHERE games.id=?1 AND o.id=?2",
            [id, *o],
        )?;
        conn.execute("DELETE FROM games WHERE id=?1", [o])?;
    }
    Ok(())
}

// ---------- library folders ----------

pub fn list_roots(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut st = conn.prepare("SELECT path FROM roots ORDER BY path COLLATE NOCASE")?;
    let rows = st.query_map([], |r| r.get(0))?;
    rows.collect()
}

pub fn add_root(conn: &Connection, path: &str) -> rusqlite::Result<()> {
    conn.execute("INSERT OR IGNORE INTO roots(path) VALUES(?1)", [path])?;
    Ok(())
}

pub fn remove_root(conn: &Connection, path: &str) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM roots WHERE path=?1", [path])?;
    Ok(())
}

// ---------- consoles ----------

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Device {
    #[serde(default)]
    pub id: i64,
    pub name: String,
    /// "tortos" (has Over The Hare) or "other".
    pub kind: String,
    /// Its address on Wi-Fi.
    #[serde(default)]
    pub host: String,
    /// Its address on the USB cable.
    #[serde(default)]
    pub usb_host: String,
    /// What answers there: "tortos", "android" (the companion app) or "" until the first connection.
    #[serde(default)]
    pub os: String,
    /// Room on it when it was last connected. `save_device` leaves this alone.
    #[serde(default)]
    pub space: Option<Space>,
}

/// The entry to connect as, now that `os` has answered at `host`. A handheld with both systems has two
/// entries with one address, and the marks of one must not be written over those of the other.
pub fn entry_for(devices: &[Device], chosen: &Device, host: &str, os: &str) -> Result<i64, String> {
    let label = |os: &str| if os == "android" { "Android" } else { "TortOS" };
    if chosen.os == os {
        return Ok(chosen.id);
    }
    let same: Vec<&Device> = devices.iter()
        .filter(|d| d.id != chosen.id && d.kind == "tortos" && !d.host.is_empty() && (d.host == host.trim() || d.host == chosen.host))
        .collect();
    if let Some(d) = same.iter().find(|d| d.os == os) {
        return Ok(d.id);
    }
    match same.iter().find(|d| d.os.is_empty()) {
        Some(d) if chosen.os.is_empty() => Err(format!(
            "\"{}\" and \"{}\" have the same address, and {} answers there now. In Setup, choose which of them is TortOS and which is Android, then connect again.",
            chosen.name, d.name, label(os))),
        // The chosen one is the other system, so this is the one left.
        Some(d) => Ok(d.id),
        None if chosen.os.is_empty() => Ok(chosen.id),
        None => Err(format!(
            "\"{}\" is {}, but {} answers at this address. Choose another console or add a new one. If it has changed for good, choose its system in Setup.",
            chosen.name, label(&chosen.os), label(os))),
    }
}

fn space(r: &rusqlite::Row) -> rusqlite::Result<Option<Space>> {
    Ok(serde_json::from_str(&r.get::<_, String>("space")?).ok())
}

pub fn set_space(conn: &Connection, device: i64, space: &Space) -> rusqlite::Result<()> {
    conn.execute("UPDATE devices SET space=?1 WHERE id=?2", params![serde_json::to_string(space).unwrap_or_default(), device])?;
    Ok(())
}

pub fn list_devices(conn: &Connection) -> rusqlite::Result<Vec<Device>> {
    let mut st = conn.prepare("SELECT id, name, kind, host, usb_host, os, space FROM devices ORDER BY id")?;
    let rows = st.query_map([], |r| Ok(Device { id: r.get(0)?, name: r.get(1)?, kind: r.get(2)?, host: r.get(3)?, usb_host: r.get(4)?, os: r.get(5)?, space: space(r)? }))?;
    rows.collect()
}

pub fn get_device(conn: &Connection, id: i64) -> rusqlite::Result<Device> {
    conn.query_row("SELECT id, name, kind, host, usb_host, os, space FROM devices WHERE id=?1", [id], |r| {
        Ok(Device { id: r.get(0)?, name: r.get(1)?, kind: r.get(2)?, host: r.get(3)?, usb_host: r.get(4)?, os: r.get(5)?, space: space(r)? })
    })
}

/// Insert (id 0) or update. Returns the id.
pub fn save_device(conn: &Connection, d: &Device) -> Result<i64, String> {
    let name = d.name.trim();
    if name.is_empty() {
        return Err("A console needs a name".into());
    }
    let kind = if d.kind == "tortos" { "tortos" } else { "other" };
    let os = if kind == "tortos" && matches!(d.os.as_str(), "tortos" | "android") { d.os.as_str() } else { "" };
    if d.id == 0 {
        conn.execute("INSERT INTO devices(name, kind, host, usb_host, os) VALUES(?1,?2,?3,?4,?5)", params![name, kind, d.host.trim(), d.usb_host.trim(), os])
            .map_err(|e| e.to_string())?;
        Ok(conn.last_insert_rowid())
    } else {
        conn.execute("UPDATE devices SET name=?1, kind=?2, host=?3, usb_host=?4, os=?5 WHERE id=?6", params![name, kind, d.host.trim(), d.usb_host.trim(), os, d.id])
            .map_err(|e| e.to_string())?;
        Ok(d.id)
    }
}

pub fn delete_device(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM devices WHERE id=?1", [id])?;
    Ok(())
}

pub fn set_on_device(conn: &mut Connection, ids: &[i64], device: i64, on: bool) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    for id in ids {
        if on {
            tx.execute("INSERT OR IGNORE INTO game_devices(game_id, device_id) VALUES(?1,?2)", params![id, device])?;
        } else {
            tx.execute("DELETE FROM game_devices WHERE game_id=?1 AND device_id=?2", params![id, device])?;
        }
    }
    tx.commit()
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn get_setting(conn: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row("SELECT value FROM settings WHERE key=?1", [key], |r| r.get(0)).optional()
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn all_settings(conn: &Connection) -> rusqlite::Result<HashMap<String, String>> {
    let mut st = conn.prepare("SELECT key, value FROM settings")?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
}

#[derive(Debug, Serialize, Clone)]
pub struct Game {
    pub id: i64,
    pub path: String,
    pub file_name: String,
    pub title: String,
    pub system: Option<String>,
    pub size: i64,
    pub rating: i64,
    pub status: String,
    pub notes: String,
    pub cover: Option<String>,
    pub missing: bool,
    pub devices: Vec<i64>,
    pub last_sent_at: Option<i64>,
    pub added_at: i64,
    pub tags: Vec<String>,
    pub play_seconds: i64,
    pub play_sessions: i64,
    pub last_played: Option<i64>,
    pub genre: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub year: Option<String>,
    pub players: Option<String>,
    pub description: Option<String>,
    pub scraped_at: Option<i64>,
    /// What the emulator names saves by: a Nintendo 3DS title id or a PSP disc id.
    pub title_id: Option<String>,
    pub encrypted: bool,
    /// Path of the game's manual (PDF).
    pub manual: Option<String>,
    /// Path of the user's own walkthrough (PDF or text).
    pub walkthrough: Option<String>,
    /// Discs the user put together, which can be taken apart again.
    pub combined: bool,
    /// Discs in the playlist, 0 for a game without one.
    pub discs: i64,
    /// Its saves are backed up on the PC, also if that was for another file of the same game.
    pub has_saves: bool,
}

const GAME_SELECT: &str = "SELECT g.id, g.path, g.file_name, g.title, g.system, g.size, g.rating, g.status, g.notes,
    g.cover, g.missing, g.on_console, g.last_sent_at, g.added_at,
    COALESCE(s.secs, 0), COALESCE(s.cnt, 0), s.last,
    g.genre, g.developer, g.publisher, g.year, g.players, g.description, g.scraped_at, g.title_id, g.encrypted, g.manual,
    EXISTS(SELECT 1 FROM playlists p WHERE p.path = g.path AND p.by_hand), g.discs,
    EXISTS(SELECT 1 FROM save_backups b JOIN games t ON t.id = b.game_id
           WHERE t.id = g.id OR (t.system = g.system AND (t.file_name = g.file_name OR t.title_id = g.title_id))), g.walkthrough
  FROM games g
  LEFT JOIN (SELECT game_id, SUM(seconds) AS secs, COUNT(*) AS cnt, MAX(started_at) AS last
             FROM play_sessions WHERE game_id IS NOT NULL GROUP BY game_id) s ON s.game_id = g.id";

fn row_to_game(r: &rusqlite::Row) -> rusqlite::Result<Game> {
    Ok(Game {
        id: r.get(0)?,
        path: r.get(1)?,
        file_name: r.get(2)?,
        title: r.get(3)?,
        system: r.get(4)?,
        size: r.get(5)?,
        rating: r.get(6)?,
        status: r.get(7)?,
        notes: r.get(8)?,
        cover: r.get(9)?,
        missing: r.get::<_, i64>(10)? != 0,
        devices: Vec::new(),
        last_sent_at: r.get(12)?,
        added_at: r.get(13)?,
        tags: Vec::new(),
        play_seconds: r.get(14)?,
        play_sessions: r.get(15)?,
        last_played: r.get(16)?,
        genre: r.get(17)?,
        developer: r.get(18)?,
        publisher: r.get(19)?,
        year: r.get(20)?,
        players: r.get(21)?,
        description: r.get(22)?,
        scraped_at: r.get(23)?,
        title_id: r.get(24)?,
        encrypted: r.get(25)?,
        manual: r.get(26)?,
        combined: r.get(27)?,
        discs: r.get(28)?,
        has_saves: r.get(29)?,
        walkthrough: r.get(30)?,
    })
}

fn tags_by_game(conn: &Connection) -> rusqlite::Result<HashMap<i64, Vec<String>>> {
    let mut st = conn.prepare(
        "SELECT gt.game_id, t.name FROM game_tags gt JOIN tags t ON t.id = gt.tag_id ORDER BY t.name COLLATE NOCASE",
    )?;
    let mut map: HashMap<i64, Vec<String>> = HashMap::new();
    let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows {
        let (id, name) = row?;
        map.entry(id).or_default().push(name);
    }
    Ok(map)
}

fn devices_by_game(conn: &Connection) -> rusqlite::Result<HashMap<i64, Vec<i64>>> {
    let mut st = conn.prepare("SELECT game_id, device_id FROM game_devices ORDER BY device_id")?;
    let mut map: HashMap<i64, Vec<i64>> = HashMap::new();
    for row in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
        let (g, d) = row?;
        map.entry(g).or_default().push(d);
    }
    Ok(map)
}

pub fn list_games(conn: &Connection) -> rusqlite::Result<Vec<Game>> {
    let mut tags = tags_by_game(conn)?;
    let mut devs = devices_by_game(conn)?;
    let mut st = conn.prepare(&format!("{GAME_SELECT} ORDER BY g.title COLLATE NOCASE, g.file_name"))?;
    let rows = st.query_map([], row_to_game)?;
    let mut out = Vec::new();
    for g in rows {
        let mut g = g?;
        g.tags = tags.remove(&g.id).unwrap_or_default();
        g.devices = devs.remove(&g.id).unwrap_or_default();
        out.push(g);
    }
    Ok(out)
}

pub fn get_game(conn: &Connection, id: i64) -> rusqlite::Result<Game> {
    let mut g = conn.query_row(&format!("{GAME_SELECT} WHERE g.id = ?1"), [id], row_to_game)?;
    let mut st = conn.prepare(
        "SELECT t.name FROM game_tags gt JOIN tags t ON t.id = gt.tag_id WHERE gt.game_id=?1 ORDER BY t.name COLLATE NOCASE",
    )?;
    g.tags = st.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let mut st = conn.prepare("SELECT device_id FROM game_devices WHERE game_id=?1 ORDER BY device_id")?;
    g.devices = st.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(g)
}

#[derive(Debug, Deserialize, Default)]
pub struct GamePatch {
    pub title: Option<String>,
    pub system: Option<String>,
    pub rating: Option<i64>,
    pub status: Option<String>,
    pub notes: Option<String>,
}

pub const STATUSES: &[&str] = &["not_played", "wishlist", "playing", "beaten", "completed", "dropped"];

pub fn update_game(conn: &Connection, id: i64, p: &GamePatch) -> Result<(), String> {
    if let Some(t) = &p.title {
        let t = t.trim();
        if t.is_empty() {
            return Err("Title cannot be empty".into());
        }
        conn.execute("UPDATE games SET title=?1 WHERE id=?2", params![t, id]).map_err(|e| e.to_string())?;
    }
    if let Some(s) = &p.system {
        let v = if s.is_empty() { None } else { Some(s.as_str()) };
        conn.execute("UPDATE games SET system=?1 WHERE id=?2", params![v, id]).map_err(|e| e.to_string())?;
    }
    if let Some(r) = p.rating {
        conn.execute("UPDATE games SET rating=?1 WHERE id=?2", params![r.clamp(0, 5), id])
            .map_err(|e| e.to_string())?;
    }
    if let Some(s) = &p.status {
        if !STATUSES.contains(&s.as_str()) {
            return Err(format!("Unknown status: {s}"));
        }
        conn.execute("UPDATE games SET status=?1 WHERE id=?2", params![s, id]).map_err(|e| e.to_string())?;
    }
    if let Some(n) = &p.notes {
        conn.execute("UPDATE games SET notes=?1 WHERE id=?2", params![n, id]).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn set_game_tags(conn: &mut Connection, id: i64, tags: &[String]) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM game_tags WHERE game_id=?1", [id])?;
    for t in tags {
        let t = t.trim();
        if t.is_empty() {
            continue;
        }
        tx.execute("INSERT OR IGNORE INTO tags(name) VALUES(?1)", [t])?;
        tx.execute(
            "INSERT OR IGNORE INTO game_tags(game_id, tag_id) SELECT ?1, id FROM tags WHERE name=?2",
            params![id, t],
        )?;
    }
    // Drop tags nobody uses any more.
    tx.execute("DELETE FROM tags WHERE id NOT IN (SELECT tag_id FROM game_tags)", [])?;
    tx.commit()
}

pub fn list_tags(conn: &Connection) -> rusqlite::Result<Vec<(String, i64)>> {
    let mut st = conn.prepare(
        "SELECT t.name, COUNT(gt.game_id) FROM tags t LEFT JOIN game_tags gt ON gt.tag_id=t.id
         GROUP BY t.id ORDER BY t.name COLLATE NOCASE",
    )?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_and_patch() {
        let mut c = open(Path::new(":memory:")).unwrap();
        c.execute(
            "INSERT INTO games(path,file_name,title,system,added_at) VALUES('a','a.nes','A','NES',0)",
            [],
        )
        .unwrap();
        set_game_tags(&mut c, 1, &["RPG".into(), "rétro".into(), " ".into()]).unwrap();
        update_game(&c, 1, &GamePatch { rating: Some(9), status: Some("beaten".into()), ..Default::default() }).unwrap();
        let g = get_game(&c, 1).unwrap();
        assert_eq!(g.tags, vec!["RPG", "rétro"]);
        assert_eq!(g.rating, 5);
        assert_eq!(g.status, "beaten");
        set_game_tags(&mut c, 1, &["RPG".into()]).unwrap();
        assert_eq!(list_tags(&c).unwrap().len(), 1);
        assert!(update_game(&c, 1, &GamePatch { status: Some("x".into()), ..Default::default() }).is_err());

        let d = save_device(&c, &Device { id: 0, name: "Miyoo".into(), kind: "other".into(), host: String::new(), usb_host: String::new(), os: String::new(), space: None }).unwrap();
        set_on_device(&mut c, &[1], d, true).unwrap();
        set_on_device(&mut c, &[1], d, true).unwrap();
        assert_eq!(get_game(&c, 1).unwrap().devices, vec![d]);
        delete_device(&c, d).unwrap();
        assert!(list_games(&c).unwrap()[0].devices.is_empty());
    }

    #[test]
    fn one_handheld_with_two_systems() {
        let d = |id: i64, host: &str, os: &str| Device { id, name: format!("C{id}"), kind: "tortos".into(), host: host.into(), usb_host: String::new(), os: os.into(), space: None };
        let go = |all: &[Device], os: &str| entry_for(all, &all[0], &all[0].host, os);
        assert_eq!(go(&[d(1, "a", "tortos"), d(2, "a", "android")], "tortos"), Ok(1));
        assert_eq!(go(&[d(1, "a", "tortos"), d(2, "a", "android")], "android"), Ok(2));
        assert_eq!(go(&[d(1, "a", "tortos"), d(2, "a", "")], "android"), Ok(2));
        assert_eq!(go(&[d(1, "a", ""), d(2, "a", "android")], "android"), Ok(2));
        assert_eq!(go(&[d(1, "a", ""), d(2, "a", "android")], "tortos"), Ok(1));
        assert_eq!(go(&[d(1, "a", ""), d(2, "b", "android")], "android"), Ok(1), "the first connection tells");
        assert!(go(&[d(1, "a", ""), d(2, "a", "")], "android").unwrap_err().contains("same address"));
        assert!(go(&[d(1, "a", "tortos"), d(2, "b", "android")], "android").unwrap_err().contains("is TortOS, but Android"));
        assert!(go(&[d(1, "", "tortos"), d(2, "", "android")], "android").is_err(), "no address is not the same address");
    }

    #[test]
    fn migrates_v1() {
        let dir = std::env::temp_dir().join(format!("rl-mig-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("old.db");
        let _ = std::fs::remove_file(&p);
        {
            let c = Connection::open(&p).unwrap();
            c.execute_batch(SCHEMA).unwrap();
            c.execute_batch(
                "INSERT INTO settings VALUES('rom_root','E:\\games'),('console_host','192.168.1.9');
                 INSERT INTO games(path,file_name,title,system,on_console,added_at) VALUES('a','a.sfc','A','SNES',1,0),('b','b.sfc','B','SNES',0,0);",
            )
            .unwrap();
        }
        let c = open(&p).unwrap();
        c.execute("INSERT INTO games(path,file_name,title,system,added_at) VALUES('m','RR (USA)_mixed.cue','RR mixed','Saturn',0)", []).unwrap();
        // Back to what version 2 looked like.
        c.execute_batch("ALTER TABLE games DROP COLUMN title_id; ALTER TABLE games DROP COLUMN encrypted; ALTER TABLE save_backups DROP COLUMN hashes; ALTER TABLE games DROP COLUMN manual; ALTER TABLE games DROP COLUMN walkthrough; ALTER TABLE games DROP COLUMN discs; DROP TABLE playlists; ALTER TABLE devices DROP COLUMN usb_host; ALTER TABLE devices DROP COLUMN os; ALTER TABLE devices DROP COLUMN space; INSERT INTO devices(name, kind, host) VALUES('Cable', 'tortos', '10.42.0.1'); PRAGMA user_version = 2;").unwrap();
        drop(c);
        let c = open(&p).unwrap();
        assert_eq!(c.query_row("SELECT title FROM games WHERE path='m'", [], |r| r.get::<_, String>(0)).unwrap(), "RR");
        assert_eq!(list_roots(&c).unwrap(), vec!["E:\\games"]);
        let devs = list_devices(&c).unwrap();
        assert_eq!((devs.len(), devs[0].kind.as_str(), devs[0].host.as_str()), (2, "tortos", "192.168.1.9"));
        assert_eq!((devs[0].usb_host.as_str(), devs[1].host.as_str(), devs[1].usb_host.as_str()), ("", "", "10.42.0.1"));
        let games = list_games(&c).unwrap();
        assert_eq!(games[0].devices, vec![devs[0].id]);
        assert!(games[1].devices.is_empty());
        drop(c);
        open(&p).unwrap(); // idempotent
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
