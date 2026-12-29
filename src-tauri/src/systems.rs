//! Systems known to TortOS (from config/systems.cfg), plus folder-name aliases
//! commonly used in PC ROM collections.

use serde::Serialize;

#[derive(Debug, Serialize, Clone, Copy)]
pub struct System {
    /// Display name.
    pub name: &'static str,
    /// Folder under Roms/ on the console. Also the system key in our DB.
    pub folder: &'static str,
    /// TortOS tag (used in play-session keys).
    pub tag: &'static str,
    /// Card accent colour.
    pub color: &'static str,
    #[serde(skip)]
    pub exts: &'static [&'static str],
    #[serde(skip)]
    pub aliases: &'static [&'static str],
}

macro_rules! sys {
    ($name:expr, $folder:expr, $tag:expr, $color:expr, [$($e:expr),*], [$($a:expr),*]) => {
        System { name: $name, folder: $folder, tag: $tag, color: $color, exts: &[$($e),*], aliases: &[$($a),*] }
    };
}

pub const SYSTEMS: &[System] = &[
    sys!("PICO-8", "Pico-8", "PICO8", "#FF77A8", ["p8", "png"], ["pico8", "pico"]),
    sys!("Arcade", "Arcade", "ARCADE", "#1FB4E0", ["zip", "7z"], ["arcade", "fbneo", "fba", "mame", "fbalpha"]),
    sys!("NES", "NES", "NES", "#C4443A", ["nes", "fds", "unf", "unif", "zip"], ["nes", "famicom", "fc", "dendy"]),
    sys!("Master System", "Master System", "SMS", "#C12216", ["sms", "zip"], ["mastersystem", "sms", "segamastersystem"]),
    sys!("Game Boy", "Game Boy", "GB", "#7E9B47", ["gb", "dmg", "zip"], ["gb", "gameboy"]),
    sys!("Genesis", "Genesis", "MD", "#3E82D6", ["md", "gen", "bin", "smd", "32x", "zip", "chd", "cue", "m3u"], ["genesis", "megadrive", "md", "smd", "segagenesis", "segamegadrive"]),
    sys!("TurboGrafx-16", "TurboGrafx-16", "PCE", "#E8641E", ["pce", "sgx", "cue", "ccd", "chd", "toc", "m3u", "zip"], ["tg16", "turbografx16", "turbografx", "pce", "pcengine"]),
    sys!("Game Gear", "Game Gear", "GG", "#00B589", ["gg", "zip"], ["gamegear", "gg"]),
    sys!("Neo Geo", "Neo Geo", "NEOGEO", "#D9A928", ["zip", "7z"], ["neogeo"]),
    sys!("SNES", "SNES", "SFC", "#816EBA", ["sfc", "smc", "zip"], ["snes", "sfc", "superfamicom", "supernintendo"]),
    sys!("Sega CD", "Sega CD", "SEGACD", "#2FA6B8", ["chd", "cue", "m3u"], ["segacd", "megacd"]),
    sys!("Sega 32X", "32X", "32X", "#EC1D25", ["32x", "zip"], ["32x", "sega32x"]),
    sys!("Saturn", "Saturn", "SATURN", "#9D2751", ["chd", "cue", "iso", "ccd", "mds", "m3u"], ["saturn", "segasaturn", "ss"]),
    sys!("PlayStation", "PlayStation", "PS", "#6A96DE", ["chd", "cue", "m3u", "pbp", "iso", "img", "ccd"], ["playstation", "ps", "psx", "ps1"]),
    sys!("Nintendo 64", "Nintendo 64", "N64", "#17A398", ["z64", "n64", "v64"], ["n64", "nintendo64"]),
    sys!("Neo Geo Pocket", "Neo Geo Pocket", "NGP", "#C2478F", ["ngp", "ngc", "ngpc", "npc", "zip"], ["ngp", "neogeopocket"]),
    sys!("Game Boy Color", "Game Boy Color", "GBC", "#E0B23A", ["gbc", "cgb", "zip"], ["gbc", "gameboycolor"]),
    sys!("Neo Geo Pocket Color", "Neo Geo Pocket Color", "NGPC", "#00AA4F", ["ngp", "ngc", "ngpc", "npc", "zip"], ["ngpc", "neogeopocketcolor"]),
    sys!("Dreamcast", "Dreamcast", "DC", "#F2906C", ["chd", "cdi", "gdi", "cue", "m3u"], ["dreamcast", "dc"]),
    sys!("Game Boy Advance", "Game Boy Advance", "GBA", "#6B5BD6", ["gba", "agb", "zip"], ["gba", "gameboyadvance"]),
    // Not a TortOS system; Android handhelds (companion) run it.
    sys!("Nintendo DS", "NDS", "NDS", "#A7A9AC", ["nds", "dsi"], ["ds", "nintendods", "ndsi"]),
    // PPSSPP and Azahar on Android handhelds (companion). EBOOT.PBP is left out: mostly PS1 games, which PPSSPP cannot run.
    sys!("PSP", "PSP", "PSP", "#4F7CAC", ["iso", "cso", "chd"], ["playstationportable", "sonypsp"]),
    sys!("Nintendo 3DS", "3DS", "3DS", "#D4477A", ["3ds", "cci", "cxi", "cia", "zcci", "zcxi", "zcia"], ["n3ds", "nintendo3ds", "new3ds"]),
    // Stella in RetroArch on Android handhelds (companion). Most ROMs are .bin, so only the folder tells them from Genesis.
    sys!("Atari 2600", "Atari 2600", "A2600", "#B5703C", ["a26", "bin", "zip"], ["atari2600", "2600", "atarivcs", "a26"]),
    // ScummVM on Android handhelds (companion). A game is a folder there, so it has no extensions: see scummvm.rs.
    sys!("ScummVM", "ScummVM", "SCUMMVM", "#CC6600", [], ["scummvm", "scummvmgames", "scumm"]),
    // Android games installed on a handheld; imported from the companion app, never scanned.
    sys!("Android", "Android", "ANDROID", "#3DDC84", [], []),
];

/// Images the library takes, but the console does not show: PlayStation there reads no .ccd.
pub fn must_convert(folder: &str, file: &std::path::Path) -> bool {
    folder == "PlayStation" && file.extension().is_some_and(|e| e.eq_ignore_ascii_case("ccd"))
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// Match a PC folder name ("snes", "Mega Drive", "Game Boy Advance") to a system.
pub fn by_dir_name(name: &str) -> Option<&'static System> {
    let n = norm(name);
    if n.is_empty() {
        return None;
    }
    SYSTEMS.iter().find(|s| norm(s.folder) == n || norm(s.name) == n || norm(s.tag) == n || s.aliases.iter().any(|a| *a == n))
}

/// Disc images and archives say nothing about the machine on their own
/// (an .iso can be Saturn, PlayStation, PSP or Xbox).
const AMBIGUOUS_EXTS: &[&str] = &[
    "zip", "7z", "bin", "img", "iso", "cue", "chd", "ccd", "mds", "cdi", "gdi", "m3u", "pbp", "toc", "png",
];

/// Match by extension, only for cartridge formats that exactly one system claims.
pub fn by_ext(ext: &str) -> Option<&'static System> {
    if AMBIGUOUS_EXTS.contains(&ext) {
        return None;
    }
    let mut found = SYSTEMS.iter().filter(|s| s.exts.contains(&ext));
    let first = found.next()?;
    if found.next().is_some() {
        None
    } else {
        Some(first)
    }
}

pub fn by_tag(tag: &str) -> Option<&'static System> {
    SYSTEMS.iter().find(|s| s.tag.eq_ignore_ascii_case(tag))
}

/// Every extension any system accepts.
pub fn is_known_ext(ext: &str) -> bool {
    SYSTEMS.iter().any(|s| s.exts.contains(&ext))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aliases() {
        assert_eq!(by_dir_name("snes").unwrap().folder, "SNES");
        assert_eq!(by_dir_name("Mega Drive").unwrap().folder, "Genesis");
        assert_eq!(by_dir_name("Game Boy Advance").unwrap().folder, "Game Boy Advance");
        assert_eq!(by_dir_name("psx").unwrap().folder, "PlayStation");
        assert!(by_dir_name("Documents").is_none());
        assert_eq!(by_ext("gba").unwrap().folder, "Game Boy Advance");
        assert!(by_ext("zip").is_none());
        assert!(by_ext("mds").is_none());
        assert_eq!(by_dir_name("SegaSaturn").unwrap().folder, "Saturn");
        assert!(by_dir_name("xbox").is_none());
        assert_eq!(by_dir_name("3ds").unwrap().name, "Nintendo 3DS");
        assert_eq!(by_dir_name("Nintendo 3DS").unwrap().folder, "3DS");
        assert_eq!(by_dir_name("PlayStation Portable").unwrap().folder, "PSP");
        assert_eq!(by_ext("cso").unwrap().folder, "PSP");
        assert_eq!(by_ext("cia").unwrap().folder, "3DS");
        for dir in ["atari2600", "Atari 2600", "Atari - 2600", "Atari VCS", "2600"] {
            assert_eq!(by_dir_name(dir).unwrap().folder, "Atari 2600", "{dir}");
        }
        assert!(by_dir_name("Atari 7800").is_none());
        assert_eq!(by_ext("a26").unwrap().folder, "Atari 2600");
        assert!(by_ext("bin").is_none());
    }
}
