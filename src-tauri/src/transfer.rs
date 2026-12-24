//! Moving a save snapshot to another console: where each file goes there and in what shape.
//! Everything here is pure; talking to the console is done in lib.rs.

use crate::saves::stem;

pub const GBA: &str = "Game Boy Advance";
const VBA_NEXT_SIZE: usize = 0x20000 + 0x2000;

/// A file of the snapshot.
pub struct Src {
    pub path: String,
    pub data: Vec<u8>,
    pub mtime: u64,
}

/// A file an emulator on the companion reads (from /api/saveplace).
#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct Place {
    pub name: String,
    pub app: String,
    pub dest: String,
    #[serde(default)]
    pub exists: bool,
    #[serde(default)]
    pub size: u64,
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct Places {
    pub places: Vec<Place>,
    pub note: Option<String>,
}

pub enum Target {
    /// `per_system`: saves/<system>/X.srm instead of saves/X.srm.
    TortOs { per_system: bool },
    Companion { saves: Places, states: Places },
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Write {
    pub from: String,
    pub to: String,
    /// The place as a person would look for it on the console.
    pub shown: String,
    pub app: String,
    pub replaces: bool,
    #[serde(skip)]
    pub data: Vec<u8>,
}

#[derive(Debug, Default, serde::Serialize)]
pub struct Plan {
    pub writes: Vec<Write>,
    /// Automatic states on the target that would be resumed instead of the moved save.
    pub remove: Vec<String>,
    pub notes: Vec<String>,
    /// The snapshot has save states this console's emulator can load.
    pub states_possible: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Family {
    TortOs,
    RetroArch,
    DraStic,
}

/// Splits a state file name into (emulator, game part, the rest starting with its separator).
fn state_parts(name: &str) -> Option<(Family, &str, &str)> {
    if let Some(i) = name.rfind(".dss") {
        let u = name[..i].rfind('_')?;
        return name[u + 1..i].chars().all(|c| c.is_ascii_digit()).then(|| (Family::DraStic, &name[..u], &name[u..]));
    }
    if let Some(left) = name.strip_suffix(".state").or_else(|| name.strip_suffix(".bmp")) {
        if let Some(i) = left.rfind('.') {
            let slot = &left[i + 1..];
            if slot == "auto" || (!slot.is_empty() && slot.chars().all(|c| c.is_ascii_digit())) {
                return Some((Family::TortOs, &name[..i], &name[i..]));
            }
        }
    }
    let i = name.rfind(".state")?;
    Some((Family::RetroArch, &name[..i], &name[i..]))
}

/// States the emulator resumes by itself when the game starts.
pub fn is_auto_state(path: &str) -> bool {
    path.starts_with("states/") && [".auto.state", ".auto.bmp", ".state.auto", ".state.auto.png"].iter().any(|s| path.ends_with(s))
}

/// The game's file on the target: same name, same name with another extension, or the same
/// name written with other punctuation. Never a guess between several.
pub fn find_rom<'a>(names: &'a [String], rom_file: &str) -> Option<&'a str> {
    if let Some(n) = names.iter().find(|n| *n == rom_file) {
        return Some(n);
    }
    let plain = |s: &str| stem(s).chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    for exact in [true, false] {
        let mut hits: Vec<&str> = names
            .iter()
            .map(String::as_str)
            .filter(|n| if exact { stem(n) == stem(rom_file) } else { plain(n) == plain(rom_file) })
            .collect();
        // x.cue + x.bin are one game: prefer the sheet, as the launcher does.
        hits.sort_by_key(|n| !matches!(n.rsplit('.').next().map(str::to_lowercase).as_deref(), Some("m3u" | "cue" | "chd")));
        if let Some(first) = hits.first() {
            return hits.iter().all(|n| stem(n) == stem(first)).then_some(*first);
        }
    }
    None
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum GbaKind {
    Sram,
    Flash64,
    Flash128,
    Eeprom,
    Unknown,
}

/// The save chip, from the marker Nintendo's library leaves in the ROM.
pub fn gba_kind(rom: &[u8]) -> GbaKind {
    let has = |m: &[u8]| rom.windows(m.len()).any(|w| w == m);
    if has(b"EEPROM_V") {
        GbaKind::Eeprom
    } else if has(b"FLASH1M_V") {
        GbaKind::Flash128
    } else if has(b"FLASH512_V") || has(b"FLASH_V") {
        GbaKind::Flash64
    } else if has(b"SRAM_V") || has(b"SRAM_F_V") {
        GbaKind::Sram
    } else {
        GbaKind::Unknown
    }
}

fn blank(b: &[u8]) -> bool {
    b.iter().all(|x| *x == 0xff) || b.iter().all(|x| *x == 0)
}

/// VBA Next keeps EEPROM behind 128 KB of flash; everyone else starts the file with it.
fn gba_raw(data: &[u8], kind: GbaKind) -> &[u8] {
    if data.len() != VBA_NEXT_SIZE {
        return data;
    }
    let (flash, eeprom) = data.split_at(0x20000);
    if kind == GbaKind::Eeprom || (kind == GbaKind::Unknown && blank(flash)) {
        eeprom
    } else {
        flash
    }
}

fn padded(raw: &[u8], size: usize) -> Vec<u8> {
    let mut v = raw[..raw.len().min(size)].to_vec();
    v.resize(size, 0xff);
    v
}

fn gba_vba_next(raw: &[u8], kind: GbaKind) -> Vec<u8> {
    let mut v = vec![0xff; VBA_NEXT_SIZE];
    let small = raw.len() <= 0x2000 || blank(&raw[0x2000..]);
    if kind != GbaKind::Eeprom {
        let n = raw.len().min(0x20000);
        v[..n].copy_from_slice(&raw[..n]);
    }
    // Unknown chip: the game only looks at its own half, so a small save can sit in both.
    if kind == GbaKind::Eeprom || (kind == GbaKind::Unknown && small) {
        let n = raw.len().min(0x2000);
        v[0x20000..0x20000 + n].copy_from_slice(&raw[..n]);
    }
    v
}

/// Plain .sav of the chip's real size.
fn gba_sav(raw: &[u8], kind: GbaKind, existing: u64) -> Vec<u8> {
    let mut size = match kind {
        GbaKind::Sram => 0x8000,
        GbaKind::Flash64 => 0x10000,
        GbaKind::Flash128 => 0x20000,
        GbaKind::Eeprom if existing == 512 => 512,
        GbaKind::Eeprom => 0x2000,
        GbaKind::Unknown if existing.is_power_of_two() && (512..=0x20000).contains(&existing) => existing as usize,
        GbaKind::Unknown => 0x8000,
    };
    while size < raw.len() && !blank(&raw[size..]) {
        size *= 2;
    }
    padded(raw, size)
}

/// Saves and states of discs that were played by themselves, given the names of the game they are one
/// of now (`discs` in the order of its playlist). A state must also say which disc is in the drive.
/// What the game has under its own name stays; of two discs the one saved last counts.
pub fn as_one_game(files: Vec<Src>, discs: &[String], rom: &str) -> (Vec<Src>, Vec<String>) {
    // The same slot under any extension: a state and its picture belong together.
    let slot = |path: &str| [".state", ".bmp", ".state.png", ".png"].iter().find_map(|e| path.strip_suffix(e)).unwrap_or(path).to_string();
    let (mut own, mut of_disc): (Vec<Src>, Vec<(usize, Src)>) = (Vec::new(), Vec::new());
    for mut f in files {
        let (dir, name) = f.path.rsplit_once('/').unwrap_or(("", &f.path));
        let is_save = f.path.starts_with("saves/");
        let mine = |g: &str| if is_save { crate::saves::owns_save(name, g) } else { crate::saves::owns_state(name, g) };
        let Some(n) = discs.iter().position(|d| mine(d)).filter(|_| !mine(rom)) else {
            own.push(f);
            continue;
        };
        // TortOS names states by the whole file name, everything else goes by the name without extension.
        let renamed = match name.strip_prefix(discs[n].as_str()).filter(|_| !is_save) {
            Some(rest) => format!("{rom}{rest}"),
            None => format!("{}{}", stem(rom), &name[stem(&discs[n]).len()..]),
        };
        f.path = format!("{dir}/{renamed}");
        // Diatom, the emulator host of TortOS, ends the state of a game with a playlist with its disc.
        if n > 0 && f.data.starts_with(b"DIATOMST") && f.data.len() > 8 && !f.data[f.data.len() - 8..].starts_with(b"DISC") {
            f.data.extend_from_slice(b"DISC");
            f.data.extend_from_slice(&(n as u32).to_le_bytes());
        }
        of_disc.push((n, f));
    }
    let taken: std::collections::HashSet<String> = own.iter().map(|f| slot(&f.path)).collect();
    let mut last: std::collections::HashMap<String, (u64, usize)> = Default::default();
    for (n, f) in &of_disc {
        let best = last.entry(slot(&f.path)).or_insert((f.mtime, *n));
        if (f.mtime, *n) > *best {
            *best = (f.mtime, *n);
        }
    }
    let mut left: Vec<String> = Vec::new();
    for (n, f) in of_disc {
        let s = slot(&f.path);
        if !taken.contains(&s) && last[&s].1 == n {
            own.push(f);
        } else if !left.contains(&discs[n]) {
            left.push(discs[n].clone());
        }
    }
    let notes = if left.is_empty() { vec![] } else { vec![format!("Some saves of {} are left out: the game has newer ones, or ones under its own name, in the same slots.", left.join(", "))] };
    (own, notes)
}

pub struct Input<'a> {
    pub system: &'a str,
    pub files: &'a [Src],
    /// The game's file name on the target.
    pub rom: &'a str,
    pub target: &'a Target,
    /// What the target has for this game now.
    pub current: &'a [String],
    /// Going back to the console it came from: every file to its own place.
    pub same_console: bool,
    pub with_states: bool,
    pub gba: GbaKind,
}

pub const STATES_NOTE: &str = "Save states can't move between different emulators; only in-game saves are copied.";

impl Input<'_> {
    #[allow(clippy::too_many_arguments)]
    fn push(&self, p: &mut Plan, from: &str, to: String, shown: String, app: &str, replaces: bool, data: Vec<u8>) {
        p.writes.push(Write { from: from.into(), replaces: replaces || self.current.contains(&to), to, shown, app: app.into(), data });
    }
}

pub fn plan(i: &Input) -> Result<Plan, String> {
    let mut p = Plan::default();
    if i.same_console {
        for f in i.files {
            i.push(&mut p, &f.path, f.path.clone(), f.path.clone(), "", false, f.data.clone());
        }
    } else {
        battery(i, &mut p)?;
        states(i, &mut p);
    }
    if !p.writes.is_empty() {
        p.remove = i.current.iter().filter(|c| is_auto_state(c) && !p.writes.iter().any(|w| &w.to == *c)).cloned().collect();
    }
    Ok(p)
}

/// Saves that are folders named by the game's id, the same in every copy of the emulator (see
/// `saves::by_id`): files go back as they are. In a folder that is written, files the backup does
/// not have must not stay among them; other save slots (folders) of the game are left alone.
pub fn plan_folders(files: &[Src], saves: &Place, states: Option<&Place>, current: &[String], with_states: bool) -> Plan {
    let folder = |path: &str| path.split('/').take(3).collect::<Vec<_>>().join("/");
    let mut p = Plan { states_possible: files.iter().any(|f| f.path.starts_with("states/")), ..Plan::default() };
    for f in files {
        let shown = match f.path.split('/').collect::<Vec<_>>()[..] {
            // Azahar's place is the title's own folder already.
            ["saves", crate::saves::N3DS, _, ref rest @ ..] | ["saves", _, ref rest @ ..] => format!("{}/{}", saves.dest, rest.join("/")),
            ["states", _, name] if with_states => {
                let dir = states.and_then(|s| s.dest.rsplit_once('/')).map_or("states", |x| x.0);
                format!("{dir}/{name}")
            }
            _ => continue,
        };
        p.writes.push(Write { from: f.path.clone(), to: f.path.clone(), shown, app: saves.app.clone(), replaces: current.contains(&f.path), data: f.data.clone() });
    }
    if p.writes.is_empty() {
        return p;
    }
    let app = &saves.app;
    let written: std::collections::HashSet<String> = p.writes.iter().filter(|w| w.to.starts_with("saves/")).map(|w| folder(&w.to)).collect();
    p.remove = current.iter().filter(|c| written.contains(&folder(c)) && !p.writes.iter().any(|w| &w.to == *c)).cloned().collect();
    if !written.is_empty() && !current.iter().any(|c| c.starts_with("saves/")) {
        p.notes.push(format!("{app} has no save of this game yet. Make sure the game is there."));
    }
    p.notes.push(format!("Close {app} completely before copying: it may not notice files changed while it is open."));
    if p.states_possible {
        p.notes.push(if app == "PPSSPP" {
            "PPSSPP may not load a save state made in a newer version.".into()
        } else {
            format!("{app} loads a save state only in the same version it was made in.")
        });
    }
    p
}

fn file_name(f: &Src) -> &str {
    f.path.rsplit('/').next().unwrap_or("")
}

fn ext(f: &Src) -> String {
    file_name(f).rsplit('.').next().unwrap_or("").to_lowercase()
}

fn battery(i: &Input, p: &mut Plan) -> Result<(), String> {
    let all: Vec<&Src> = i.files.iter().filter(|f| f.path.starts_with("saves/")).collect();
    let to_drastic = matches!(i.target, Target::Companion { saves, .. } if saves.places.iter().any(|x| x.app == "DraStic"));
    let ds: Vec<&Src> = all.iter().copied().filter(|f| ext(f) == "dsv").collect();
    let plain: Vec<&Src> = all.iter().copied().filter(|f| matches!(ext(f).as_str(), "srm" | "sav")).collect();
    let others: Vec<&str> = all.iter().filter(|f| !matches!(ext(f).as_str(), "srm" | "sav" | "dsv")).map(|f| file_name(f)).collect();
    if !others.is_empty() {
        p.notes.push(format!("Not copied, only its own emulator can read it: {}.", others.join(", ")));
    }
    let nothing = ds.is_empty() && plain.is_empty();
    let mut usable = if to_drastic { ds } else { plain };
    if usable.is_empty() && !nothing {
        p.notes.push("DraStic and other Nintendo DS emulators store saves differently; converting between them is not supported.".into());
    }
    // Several emulators on one handheld: the most recently written save wins.
    usable.sort_by_key(|f| (std::cmp::Reverse(f.mtime), ext(f) != "srm"));
    let Some(f) = usable.first() else { return Ok(()) };
    if usable.iter().any(|g| g.data != f.data) {
        p.notes.push(format!("The backup has saves from several emulators; the most recent one is used: {}.", file_name(f)));
    }
    if f.data.starts_with(b"#RZIPv") {
        return Err("This save is compressed by RetroArch. Turn off Settings → Saving → SaveRAM Compression there, save in the game and back up again.".into());
    }
    let gba = i.system == GBA;
    let raw: &[u8] = if gba { gba_raw(&f.data, i.gba) } else { &f.data };
    if blank(raw) {
        return Err("The save in this backup is empty.".into());
    }
    match i.target {
        Target::TortOs { per_system } => {
            let name = format!("{}.srm", stem(i.rom));
            let to = if *per_system { format!("saves/{}/{name}", i.system) } else { format!("saves/{name}") };
            let data = if gba { padded(raw, 0x20000) } else { raw.to_vec() };
            i.push(p, &f.path, to.clone(), to, "", false, data);
        }
        Target::Companion { saves, .. } => {
            for pl in &saves.places {
                let vba = pl.size as usize == VBA_NEXT_SIZE || pl.dest.contains("/VBA Next/");
                let data = match (gba, pl.name.ends_with(".sav")) {
                    (true, true) => gba_sav(raw, i.gba, pl.size),
                    (true, false) if vba => gba_vba_next(raw, i.gba),
                    (true, false) => padded(raw, 0x20000),
                    _ => raw.to_vec(),
                };
                i.push(p, &f.path, format!("saves/{}/{}", i.system, pl.name), pl.dest.clone(), &pl.app, pl.exists, data);
            }
            p.notes.extend(saves.note.clone());
            if saves.places.iter().any(|x| x.app == "GBA DS") {
                p.notes.push("GBA DS keeps its own automatic state, which is not touched: start the game anew there, or the old progress may come back.".into());
            }
            if i.system == "Saturn" {
                p.notes.push("Saturn emulators lay out their saves differently; the game may not see this one.".into());
            }
        }
    }
    Ok(())
}

fn states(i: &Input, p: &mut Plan) {
    let all: Vec<(&Src, Family, &str)> = i
        .files
        .iter()
        .filter(|f| f.path.starts_with("states/"))
        .filter_map(|f| state_parts(file_name(f)).map(|(fam, _, rest)| (f, fam, rest)))
        .collect();
    if all.is_empty() {
        return;
    }
    let place = match i.target {
        Target::TortOs { .. } => None,
        Target::Companion { states, .. } => states.places.first(),
    };
    let to = match i.target {
        Target::TortOs { .. } => Some(Family::TortOs),
        Target::Companion { .. } => place.map(|x| if x.app == "DraStic" { Family::DraStic } else { Family::RetroArch }),
    };
    if !all.iter().any(|x| Some(x.1) == to) {
        p.notes.push(STATES_NOTE.into());
        return;
    }
    p.states_possible = true;
    if !i.with_states {
        return;
    }
    for (f, _, rest) in all.iter().filter(|x| Some(x.1) == to) {
        match place {
            None => {
                let dir = f.path.rsplit_once('/').map_or("", |x| x.0);
                let to = format!("{dir}/{}{rest}", i.rom);
                i.push(p, &f.path, to.clone(), to, "", false, f.data.clone());
            }
            Some(pl) => {
                let name = format!("{}{rest}", stem(i.rom));
                let dir = pl.dest.rsplit_once('/').map_or("", |x| x.0);
                i.push(p, &f.path, format!("states/{}/{name}", i.system), format!("{dir}/{name}"), &pl.app, false, f.data.clone());
            }
        }
    }
    if to == Some(Family::RetroArch) {
        p.notes.push("RetroArch loads a save state only in the same core it was made in.".into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_of_discs_become_the_games() {
        let discs = ["G (CD1).cue".to_string(), "G (CD2).cue".to_string()];
        let src = |path: &str, data: &[u8], mtime| Src { path: path.into(), data: data.into(), mtime };
        let (files, notes) = as_one_game(
            vec![
                src("saves/G (CD1).srm", b"card", 5),
                src("states/PlayStation/G (CD1).cue.1.state", b"DIATOMST one", 5),
                src("states/PlayStation/G (CD1).cue.1.bmp", b"pic", 5),
                src("states/PlayStation/G (CD2).cue.2.state", b"DIATOMST two", 6),
                src("states/PlayStation/G (CD2).cue.1.state", b"DIATOMST old", 4),
                src("states/PlayStation/G (CD1).cue.auto.state", b"DIATOMST auto", 9),
                src("states/PlayStation/G.m3u.auto.state", b"own", 1),
                src("states/PlayStation/G (CD2).state1", b"ra", 1),
            ],
            &discs,
            "G.m3u",
        );
        let mut got: Vec<(&str, &[u8])> = files.iter().map(|f| (f.path.as_str(), &f.data[..])).collect();
        got.sort();
        assert_eq!(got, [
            ("saves/G.srm", &b"card"[..]),
            ("states/PlayStation/G.m3u.1.bmp", b"pic"),
            ("states/PlayStation/G.m3u.1.state", b"DIATOMST one"),
            ("states/PlayStation/G.m3u.2.state", b"DIATOMST twoDISC\x01\0\0\0"),
            ("states/PlayStation/G.m3u.auto.state", b"own"),
            ("states/PlayStation/G.state1", b"ra"),
        ]);
        assert_eq!(notes.len(), 1);
    }

    fn src(path: &str, data: Vec<u8>, mtime: u64) -> Src {
        Src { path: path.into(), data, mtime }
    }
    fn place(name: &str, app: &str, dest: &str, size: u64) -> Place {
        Place { name: name.into(), app: app.into(), dest: dest.into(), exists: size > 0, size }
    }
    fn companion(saves: Vec<Place>, states: Vec<Place>) -> Target {
        Target::Companion { saves: Places { places: saves, note: None }, states: Places { places: states, note: None } }
    }
    fn go(system: &str, files: &[Src], rom: &str, target: &Target, current: &[&str], with_states: bool, gba: GbaKind) -> Plan {
        let current: Vec<String> = current.iter().map(|s| s.to_string()).collect();
        plan(&Input { system, files, rom, target, current: &current, same_console: false, with_states, gba }).unwrap()
    }
    fn tos(p: &Plan) -> Vec<&str> {
        p.writes.iter().map(|w| w.to.as_str()).collect()
    }

    #[test]
    fn tortos_flat_and_per_system() {
        let f = [src("saves/Sonic.srm", vec![1, 2], 0), src("states/Genesis/Sonic.md.1.state", vec![3], 0), src("states/Genesis/Sonic.md.1.bmp", vec![4], 0)];
        let flat = Target::TortOs { per_system: false };
        let p = go("Genesis", &f, "Sonic (W).bin", &flat, &["saves/Sonic (W).srm", "states/Genesis/Sonic (W).bin.auto.state"], false, GbaKind::Unknown);
        assert_eq!(tos(&p), ["saves/Sonic (W).srm"]);
        assert!(p.writes[0].replaces && p.states_possible);
        // The old automatic state would be resumed and hide the moved save.
        assert_eq!(p.remove, ["states/Genesis/Sonic (W).bin.auto.state"]);
        let p = go("Genesis", &f, "Sonic.md", &Target::TortOs { per_system: true }, &[], true, GbaKind::Unknown);
        assert_eq!(tos(&p), ["saves/Genesis/Sonic.srm", "states/Genesis/Sonic.md.1.state", "states/Genesis/Sonic.md.1.bmp"]);
        assert!(p.remove.is_empty());
        let p = go("Genesis", &f, "Sonic (W).bin", &flat, &[], true, GbaKind::Unknown);
        assert_eq!(p.writes[1].to, "states/Genesis/Sonic (W).bin.1.state");
    }

    #[test]
    fn tortos_to_companion_and_back() {
        let mut eeprom = vec![0xff; 0x20000];
        eeprom[..4].copy_from_slice(b"LoTR");
        let f = [src("saves/Game.srm", eeprom, 0), src("states/Game Boy Advance/Game.gba.auto.state", vec![3], 0)];
        let t = companion(
            vec![place("Game.srm", "RetroArch", "/sd/RetroArch/saves/VBA Next/Game.srm", 0), place("Game.sav", "GBA DS", "/sd/Games/gba/Game.sav", 0)],
            vec![place("Game.state", "RetroArch", "/sd/RetroArch/states/VBA Next/Game.state", 0)],
        );
        let p = go(GBA, &f, "Game.gba", &t, &[], true, GbaKind::Eeprom);
        assert_eq!(tos(&p), ["saves/Game Boy Advance/Game.srm", "saves/Game Boy Advance/Game.sav"]);
        assert_eq!(p.writes[0].shown, "/sd/RetroArch/saves/VBA Next/Game.srm");
        assert_eq!((p.writes[0].data.len(), &p.writes[0].data[0x20000..0x20004]), (VBA_NEXT_SIZE, &b"LoTR"[..]));
        assert_eq!((p.writes[1].data.len(), &p.writes[1].data[..4]), (0x2000, &b"LoTR"[..]));
        assert!(!p.states_possible && p.notes.iter().any(|n| n == STATES_NOTE));
        // And back: what VBA Next wrote becomes an mGBA file again.
        let back = [src("saves/Game Boy Advance/Game.srm", p.writes[0].data.clone(), 0)];
        let p = go(GBA, &back, "Game.gba", &Target::TortOs { per_system: false }, &[], false, GbaKind::Eeprom);
        assert_eq!((p.writes[0].data.len(), &p.writes[0].data[..4]), (0x20000, &b"LoTR"[..]));
    }

    #[test]
    fn gba_chips() {
        let mut sram = vec![0xff; VBA_NEXT_SIZE];
        sram[0x7000] = 7;
        let sav = gba_sav(gba_raw(&sram, GbaKind::Sram), GbaKind::Sram, 0);
        assert_eq!((sav.len(), sav[0x7000]), (0x8000, 7));
        // Data past the expected size is never cut off.
        let mut big = vec![0xff; 0x20000];
        big[0x9000] = 1;
        assert_eq!(gba_sav(&big, GbaKind::Sram, 0).len(), 0x10000);
        let v = gba_vba_next(b"abcd", GbaKind::Unknown);
        assert_eq!((&v[..4], &v[0x20000..0x20004]), (&b"abcd"[..], &b"abcd"[..]));
        assert_eq!(gba_kind(b"xxSRAM_F_V102"), GbaKind::Sram);
        assert_eq!(gba_kind(b"xxFLASH1M_V102"), GbaKind::Flash128);
        assert_eq!(gba_kind(b"EEPROM_V124"), GbaKind::Eeprom);
    }

    #[test]
    fn newest_emulator_wins() {
        let f = [src("saves/Game Boy Advance/M.srm", vec![1; 0x8000], 10), src("saves/Game Boy Advance/M.sav", vec![2; 0x8000], 20)];
        let p = go(GBA, &f, "M.gba", &Target::TortOs { per_system: false }, &[], false, GbaKind::Sram);
        assert_eq!((p.writes.len(), p.writes[0].data[0], p.notes.len()), (1, 2, 1));
    }

    #[test]
    fn drastic() {
        let f = [src("saves/NDS/P.dsv", vec![1], 0), src("states/NDS/P_0.dss", vec![2], 0)];
        let t = companion(vec![place("P (E).dsv", "DraStic", "/sd/DraStic/backup/P (E).dsv", 0)], vec![place("P (E).state", "DraStic", "/sd/DraStic/savestates/P (E).state", 0)]);
        let p = go("NDS", &f, "P (E).nds", &t, &[], true, GbaKind::Unknown);
        assert_eq!(tos(&p), ["saves/NDS/P (E).dsv", "states/NDS/P (E)_0.dss"]);
        assert_eq!(p.writes[1].shown, "/sd/DraStic/savestates/P (E)_0.dss");
        let ra = companion(vec![place("P.srm", "RetroArch", "/sd/RetroArch/saves/P.srm", 0)], vec![]);
        let p = go("NDS", &f, "P.nds", &ra, &[], true, GbaKind::Unknown);
        assert!(p.writes.is_empty() && p.notes.len() == 2);
    }

    #[test]
    fn retroarch_states() {
        let f = [src("saves/SNES/X.srm", vec![1], 0), src("states/SNES/X.state1", vec![2], 0), src("states/SNES/X.state.auto", vec![3], 0)];
        let t = companion(vec![place("Y.srm", "RetroArch", "/r/saves/Snes9x/Y.srm", 0)], vec![place("Y.state", "RetroArch", "/r/states/Snes9x/Y.state", 0)]);
        let p = go("SNES", &f, "Y.sfc", &t, &["states/SNES/Y.state.auto"], true, GbaKind::Unknown);
        assert_eq!(tos(&p), ["saves/SNES/Y.srm", "states/SNES/Y.state1", "states/SNES/Y.state.auto"]);
        assert!(p.remove.is_empty() && p.writes[2].replaces);
    }

    #[test]
    fn back_to_the_same_console() {
        let f = [src("saves/S.srm", vec![], 0), src("states/Genesis/pico/S.md.1.state", vec![2], 0)];
        let cur = vec!["states/Genesis/S.md.auto.state".to_string()];
        let p = plan(&Input {
            system: "Genesis",
            files: &f,
            rom: "S.md",
            target: &Target::TortOs { per_system: true },
            current: &cur,
            same_console: true,
            with_states: false,
            gba: GbaKind::Unknown,
        })
        .unwrap();
        assert_eq!(tos(&p), ["saves/S.srm", "states/Genesis/pico/S.md.1.state"]);
        assert_eq!(p.remove, cur);
    }

    #[test]
    fn nintendo_3ds() {
        let id = "00040000001BFB00";
        let f = [src(&format!("saves/3DS/{id}/00000001/p/a.sav"), vec![1], 0), src(&format!("saves/3DS/{id}/00000001.metadata"), vec![2], 0), src(&format!("states/3DS/{id}.01.cst"), vec![3], 0)];
        let (sv, st) = (place(id, "Azahar", "/sd/Azahar/title/data", 0), place(id, "Azahar", "/sd/Azahar/states/x", 0));
        let cur = [f[0].path.clone(), format!("saves/3DS/{id}/00000001/p/b.sav"), format!("states/3DS/{id}.02.cst")];
        let p = plan_folders(&f, &sv, Some(&st), &cur, false);
        assert_eq!(p.writes.iter().map(|w| (w.shown.as_str(), w.replaces)).collect::<Vec<_>>(), [("/sd/Azahar/title/data/00000001/p/a.sav", true), ("/sd/Azahar/title/data/00000001.metadata", false)]);
        assert_eq!(p.remove, [cur[1].clone()], "a stray save file goes, a state stays");
        assert!(p.states_possible);
        let p = plan_folders(&f, &sv, Some(&st), &[], true);
        assert_eq!((p.writes[2].shown.as_str(), p.remove.len(), p.notes.len()), ("/sd/Azahar/states/00040000001BFB00.01.cst", 0, 3));
        // Only a state in the backup: the save there is left alone.
        assert!(plan_folders(&f[2..], &sv, Some(&st), &cur, true).remove.is_empty());
        assert!(plan_folders(&f[2..], &sv, Some(&st), &cur, false).writes.is_empty());
    }

    #[test]
    fn psp() {
        let f = [src("saves/PSP/UCES00422DATA00/PARAM.SFO", vec![1], 0), src("states/PSP/UCES00422_1.00_0.ppst", vec![2], 0), src("states/PSP/UCES00422_1.00_0.jpg", vec![3], 0)];
        let (sv, st) = (place("UCES00422", "PPSSPP", "/sd/PSP/SAVEDATA", 0), place("UCES00422", "PPSSPP", "/sd/PSP/PPSSPP_STATE/UCES00422", 0));
        let cur = ["saves/PSP/UCES00422DATA00/OLD.BIN", "saves/PSP/UCES00422DATA01/PARAM.SFO"].map(String::from);
        let p = plan_folders(&f, &sv, Some(&st), &cur, true);
        assert_eq!(p.writes.iter().map(|w| w.shown.as_str()).collect::<Vec<_>>(),
            ["/sd/PSP/SAVEDATA/UCES00422DATA00/PARAM.SFO", "/sd/PSP/PPSSPP_STATE/UCES00422_1.00_0.ppst", "/sd/PSP/PPSSPP_STATE/UCES00422_1.00_0.jpg"]);
        assert_eq!(p.remove, [cur[0].clone()], "another save slot is not touched");
    }

    #[test]
    fn rom_on_the_target() {
        let l = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(find_rom(&l(&["A.zip", "A.gba"]), "A.gba"), Some("A.gba"));
        assert_eq!(find_rom(&l(&["A (USA).zip"]), "A (USA).gba"), Some("A (USA).zip"));
        assert_eq!(find_rom(&l(&["A_(USA).gba", "B.gba"]), "A (USA).gba"), Some("A_(USA).gba"));
        assert_eq!(find_rom(&l(&["A (Europe).gba"]), "A (USA).gba"), None);
        assert_eq!(find_rom(&l(&["A_(USA).gba", "A-(USA).gba"]), "A (USA).gba"), None);
        assert_eq!(find_rom(&l(&["D.bin", "D.cue"]), "D.chd"), Some("D.cue"));
    }
}
