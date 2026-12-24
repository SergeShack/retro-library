//! Imports play sessions from TortOS library.db (settings table, keys `sess.*`).
//!   key:   sess.<unix_start>.<ms_clock>.<TAG>\t<rom path>
//!   value: <seconds>\t<state>

use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, PartialEq)]
pub struct Sess {
    pub key: String,
    pub started_at: i64,
    pub tag: String,
    pub rom: String,
    pub seconds: i64,
    pub state: String,
}

pub fn parse_session(key: &str, value: &str) -> Option<Sess> {
    let rest = key.strip_prefix("sess.")?;
    let (meta, rom) = rest.split_once('\t')?;
    let mut parts = meta.splitn(3, '.');
    let started_at: i64 = parts.next()?.parse().ok()?;
    let _ms = parts.next()?;
    let tag = parts.next()?.to_string();
    let (secs, state) = value.split_once('\t').unwrap_or((value, ""));
    Some(Sess {
        key: key.to_string(),
        started_at,
        tag,
        rom: rom.to_string(),
        seconds: secs.trim().parse().unwrap_or(0),
        state: state.trim().to_string(),
    })
}

#[derive(Debug, Serialize, Default)]
pub struct StatsResult {
    pub sessions: usize,
    pub matched: usize,
    pub unmatched_roms: Vec<String>,
}

fn basename(p: &str) -> &str {
    p.rsplit(['/', '\\']).next().unwrap_or(p)
}

/// `console_db` is a downloaded copy of library.db (with its -wal next to it).
pub fn import(conn: &mut Connection, console_db: &Path) -> Result<StatsResult, String> {
    let src = Connection::open_with_flags(console_db, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .map_err(|e| format!("Cannot open library.db: {e}"))?;
    let mut st = src
        .prepare("SELECT key, value FROM settings WHERE key LIKE 'sess.%'")
        .map_err(|e| format!("library.db does not look like a TortOS database: {e}"))?;
    let sessions: Vec<Sess> = st
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .filter_map(|(k, v)| parse_session(&k, &v))
        .collect();

    let mut res = StatsResult::default();
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    {
        let mut find_exact = tx
            .prepare("SELECT id FROM games WHERE system=?1 AND file_name=?2 ORDER BY missing LIMIT 1")
            .map_err(|e| e.to_string())?;
        let mut find_name = tx
            .prepare("SELECT id FROM games WHERE file_name=?1 ORDER BY missing LIMIT 1")
            .map_err(|e| e.to_string())?;
        let mut ins = tx
            .prepare(
                "INSERT INTO play_sessions(key, game_id, tag, rom, started_at, seconds, state)
                 VALUES(?1,?2,?3,?4,?5,?6,?7)
                 ON CONFLICT(key) DO UPDATE SET game_id=COALESCE(excluded.game_id, play_sessions.game_id),
                   seconds=excluded.seconds, state=excluded.state",
            )
            .map_err(|e| e.to_string())?;
        // Discs played on their own before they became one game with a playlist.
        let mut discs: HashMap<String, i64> = HashMap::new();
        {
            let mut lists = tx.prepare("SELECT id, path FROM games WHERE missing=0 AND lower(file_name) LIKE '%.m3u'").map_err(|e| e.to_string())?;
            let rows = lists.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))).map_err(|e| e.to_string())?;
            for (id, path) in rows.flatten() {
                discs.extend(crate::playlists::discs_of(Path::new(&path)).iter().filter_map(|d| Some((d.file_name()?.to_string_lossy().to_string(), id))));
            }
        }
        for s in &sessions {
            let file = basename(&s.rom);
            let folder = crate::systems::by_tag(&s.tag).map(|x| x.folder);
            let mut id: Option<i64> = None;
            if let Some(f) = folder {
                id = find_exact.query_row(params![f, file], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
            }
            if id.is_none() {
                id = find_name.query_row([file], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
            }
            let id = id.or_else(|| discs.get(file).copied());
            if id.is_some() {
                res.matched += 1;
            } else if !res.unmatched_roms.iter().any(|r| r == file) {
                res.unmatched_roms.push(file.to_string());
            }
            ins.execute(params![s.key, id, s.tag, s.rom, s.started_at, s.seconds, s.state])
                .map_err(|e| e.to_string())?;
            res.sessions += 1;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses() {
        let s = parse_session("sess.1734600000.123456.SFC\t/mnt/SDCARD/Roms/SNES/Chrono Trigger (USA).sfc", "3600\tmenu").unwrap();
        assert_eq!(s.started_at, 1734600000);
        assert_eq!(s.tag, "SFC");
        assert_eq!(s.seconds, 3600);
        assert_eq!(s.state, "menu");
        assert_eq!(basename(&s.rom), "Chrono Trigger (USA).sfc");
        assert!(parse_session("fav.SFC\tx", "1").is_none());
    }

    #[test]
    fn imports() {
        let dir = std::env::temp_dir().join(format!("rl-stats-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dbp = dir.join("library.db");
        let _ = std::fs::remove_file(&dbp);
        let src = Connection::open(&dbp).unwrap();
        src.execute_batch(
            "CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT);
             INSERT INTO settings VALUES('sess.100.1.SFC\t/mnt/SDCARD/Roms/SNES/CT.sfc','60\tquit');
             INSERT INTO settings VALUES('sess.200.2.SFC\t/mnt/SDCARD/Roms/SNES/CT.sfc','120\topen');
             INSERT INTO settings VALUES('sess.300.3.GBA\t/mnt/SDCARD/Roms/Game Boy Advance/X.gba','5\tquit');
             INSERT INTO settings VALUES('recent','x');",
        )
        .unwrap();
        drop(src);
        let mut c = crate::db::open(Path::new(":memory:")).unwrap();
        c.execute("INSERT INTO games(path,file_name,title,system,added_at) VALUES('p','CT.sfc','CT','SNES',0)", [])
            .unwrap();
        let r = import(&mut c, &dbp).unwrap();
        assert_eq!((r.sessions, r.matched), (3, 2));
        assert_eq!(r.unmatched_roms, vec!["X.gba"]);
        let g = crate::db::get_game(&c, 1).unwrap();
        assert_eq!((g.play_seconds, g.play_sessions, g.last_played), (180, 2, Some(200)));
        // Re-import is idempotent.
        import(&mut c, &dbp).unwrap();
        assert_eq!(crate::db::get_game(&c, 1).unwrap().play_sessions, 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
