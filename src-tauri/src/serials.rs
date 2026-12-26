//! The product code inside a game file. It tells which game it is when the file name does not
//! ("Image.cue", "czn-zura.v64"). PSP and 3DS files are read in psp.rs and titles.rs.

use crate::{companion_files, playlists};
use std::io::Read;
use std::path::Path;

/// PlayStation keeps its program, named by the serial, near the start of the disc.
const DISC_HEAD: u64 = 2 << 20;

pub fn read(system: &str, rom: &Path) -> Option<String> {
    match system {
        "Game Boy Advance" => gba(&head(rom, 0xC0)?),
        "NDS" => code(head(rom, 0x10)?.get(0x0C..0x10)?),
        "Nintendo 64" => n64(head(rom, 0x40)?),
        "PlayStation" => psx(rom),
        _ => None,
    }
}

fn head(path: &Path, n: u64) -> Option<Vec<u8>> {
    let mut b = Vec::new();
    std::fs::File::open(path).ok()?.take(n).read_to_end(&mut b).ok()?;
    Some(b)
}

fn code(b: &[u8]) -> Option<String> {
    b.iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()).then(|| String::from_utf8_lossy(b).into_owned())
}

fn gba(b: &[u8]) -> Option<String> {
    // Every cartridge has this byte here; a zip does not.
    (b.get(0xB2) == Some(&0x96)).then(|| code(&b[0xAC..0xB0])).flatten()
}

fn n64(mut b: Vec<u8>) -> Option<String> {
    match b.get(..4)? {
        [0x80, 0x37, ..] => {}
        [0x37, 0x80, ..] => b.chunks_exact_mut(2).for_each(|c| c.reverse()),
        [0x40, 0x12, ..] => b.chunks_exact_mut(4).for_each(|c| c.reverse()),
        _ => return None,
    }
    code(b.get(0x3B..0x3F)?)
}

fn psx(rom: &Path) -> Option<String> {
    let disc = playlists::discs_of(rom).into_iter().next().unwrap_or_else(|| rom.to_path_buf());
    let image = |p: &Path| p.extension().is_some_and(|e| ["bin", "img", "iso"].iter().any(|x| e.eq_ignore_ascii_case(x)));
    let mut files = companion_files(&disc);
    files.push(disc);
    let data = head(files.iter().find(|p| image(p))?, DISC_HEAD)?;
    data.windows(11).find_map(psx_name)
}

/// "SLUS_007.89" -> "SLUS-00789".
fn psx_name(w: &[u8]) -> Option<String> {
    let maker = matches!(&w[..4], [b'S' | b'P', b'C' | b'L' | b'A', b'U' | b'E' | b'P' | b'K', b'A'..=b'Z']);
    let digits = |b: &[u8]| b.iter().all(u8::is_ascii_digit);
    let ok = maker && matches!(w[4], b'_' | b'-') && digits(&w[5..8]) && w[8] == b'.' && digits(&w[9..11]);
    ok.then(|| String::from_utf8_lossy(&[&w[..4], b"-", &w[5..8], &w[9..11]].concat()).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;

    #[test]
    fn cartridges() {
        let mut g = vec![0; 0xC0];
        g[0xAC..0xB0].copy_from_slice(b"BMXE");
        assert_eq!(gba(&g), None);
        g[0xB2] = 0x96;
        assert_eq!(gba(&g).as_deref(), Some("BMXE"));

        let mut z = vec![0; 0x40];
        z[..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
        z[0x3B..0x3F].copy_from_slice(b"CZLE");
        let swapped = |n: usize| z.chunks(n).flat_map(|c| c.iter().rev().copied()).collect::<Vec<u8>>();
        for b in [z.clone(), swapped(2), swapped(4)] {
            assert_eq!(n64(b).as_deref(), Some("CZLE"));
        }
        assert_eq!(n64(b"PK\x03\x04".to_vec()), None);
    }

    #[test]
    fn playstation_discs() {
        let t = TempDir::new();
        let put = |n: &str, b: &[u8]| std::fs::write(t.path().join(n), b).unwrap();
        put("Image.cue", b"FILE \"Image.bin\" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\n");
        put("Image.bin", &[&[0u8; 5000][..], b"BOOT = cdrom:\\SLUS_007.89;1"].concat());
        assert_eq!(read("PlayStation", &t.path().join("Image.cue")).as_deref(), Some("SLUS-00789"));
        put("Homebrew.iso", b"PSX.EXE;1");
        assert_eq!(read("PlayStation", &t.path().join("Homebrew.iso")), None);
        assert_eq!(read("PlayStation", &t.path().join("gone.cue")), None);
    }
}
