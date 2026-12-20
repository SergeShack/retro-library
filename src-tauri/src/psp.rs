//! The disc id ("UCES00422") of a PlayStation Portable image: PPSSPP names saves and states by it.
//! Read from PSP_GAME/PARAM.SFO inside an .iso or a .cso. A .chd is not opened.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const SECTOR: u64 = 2048;

pub fn read(path: &Path) -> Option<String> {
    disc_id(std::fs::File::open(path).ok()?)
}

/// `AAAA00000`, as on the disc.
pub fn is_id(s: &str) -> bool {
    s.len() == 9 && s.bytes().enumerate().all(|(i, b)| if i < 4 { b.is_ascii_uppercase() } else { b.is_ascii_digit() })
}

fn le16(b: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?) as usize)
}
fn le32(b: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize)
}

/// A .cso keeps the image in blocks, each packed on its own, behind a table of where they start.
#[derive(Clone, Copy)]
struct Cso {
    block: u64,
    shift: u32,
}

struct Image<R> {
    file: R,
    cso: Option<Cso>,
}

impl<R: Read + Seek> Image<R> {
    fn open(mut file: R) -> Option<Self> {
        let mut h = [0; 24];
        file.read_exact(&mut h).ok()?;
        let cso = if &h[..4] == b"CISO" {
            let block = le32(&h, 16)? as u64;
            if !(SECTOR..=1 << 24).contains(&block) || !block.is_power_of_two() || h[20] > 1 || h[21] > 31 {
                return None;
            }
            Some(Cso { block, shift: h[21] as u32 })
        } else {
            None
        };
        Some(Image { file, cso })
    }

    fn raw(&mut self, at: u64, len: usize) -> Option<Vec<u8>> {
        let mut b = vec![0; len];
        self.file.seek(SeekFrom::Start(at)).ok()?;
        self.file.read_exact(&mut b).ok()?;
        Some(b)
    }

    fn sector(&mut self, n: u64) -> Option<Vec<u8>> {
        let Some(Cso { block, shift }) = self.cso else { return self.raw(n * SECTOR, SECTOR as usize) };
        let (index, inside) = (n * SECTOR / block, (n * SECTOR % block) as usize);
        let table = self.raw(24 + index * 4, 8)?;
        let (a, b) = (le32(&table, 0)? as u64, le32(&table, 4)? as u64);
        let place = |x: u64| (x & 0x7fff_ffff) << shift;
        let size = place(b).checked_sub(place(a)).filter(|s| *s <= 2 * block)?;
        let data = if a >> 31 == 1 {
            self.raw(place(a), block as usize)?
        } else {
            let packed = self.raw(place(a), size as usize)?;
            let mut out = Vec::new();
            // Padding after the packed data is fine; what was unpacked before it counts.
            let _ = flate2::read::DeflateDecoder::new(&packed[..]).take(block).read_to_end(&mut out);
            out
        };
        data.get(inside..inside + SECTOR as usize).map(<[u8]>::to_vec)
    }

    fn read(&mut self, first: u64, len: usize) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        for n in 0..(len as u64).div_ceil(SECTOR) {
            out.extend(self.sector(first + n)?);
        }
        out.truncate(len);
        Some(out)
    }

    /// First sector and size of a name in an ISO 9660 folder.
    fn find(&mut self, dir: (u64, usize), name: &str) -> Option<(u64, usize)> {
        let data = self.read(dir.0, dir.1.min(1 << 20))?;
        let mut at = 0;
        while at < data.len() {
            let len = data[at] as usize;
            if len == 0 {
                at = (at / SECTOR as usize + 1) * SECTOR as usize; // records do not cross sectors
                continue;
            }
            let r = data.get(at..at + len)?;
            let file = r.get(33..33 + *r.get(32)? as usize)?;
            if file.split(|b| *b == b';').next()?.eq_ignore_ascii_case(name.as_bytes()) {
                return Some((le32(r, 2)? as u64, le32(r, 10)?));
            }
            at += len;
        }
        None
    }
}

pub fn disc_id(file: impl Read + Seek) -> Option<String> {
    let mut img = Image::open(file)?;
    let volume = img.sector(16)?;
    if &volume[1..6] != b"CD001" {
        return None;
    }
    let root = (le32(&volume, 158)? as u64, le32(&volume, 166)?);
    let game = img.find(root, "PSP_GAME")?;
    let sfo = img.find(game, "PARAM.SFO")?;
    let sfo = img.read(sfo.0, sfo.1.min(1 << 16))?;
    sfo_text(&sfo, "DISC_ID").filter(|id| is_id(id))
}

/// A text value of a PARAM.SFO.
fn sfo_text(b: &[u8], key: &str) -> Option<String> {
    if b.get(..4)? != b"\0PSF" {
        return None;
    }
    let (keys, values) = (le32(b, 8)?, le32(b, 12)?);
    let text = |at: usize| b.get(at..).and_then(|s| s.split(|c| *c == 0).next()).map(|s| String::from_utf8_lossy(s).to_string());
    for e in (0..le32(b, 16)?.min(256)).map(|i| 20 + i * 16) {
        if text(keys + le16(b, e)?)? == key {
            return text(values + le32(b, e + 12)?);
        }
    }
    None
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn make_sfo(pairs: &[(&str, &str)]) -> Vec<u8> {
        let (mut keys, mut values, mut table) = (vec![], vec![], vec![]);
        for (k, v) in pairs {
            table.extend((keys.len() as u16).to_le_bytes());
            table.extend(0x0204u16.to_le_bytes());
            table.extend((v.len() as u32 + 1).to_le_bytes());
            table.extend((v.len() as u32 + 1).to_le_bytes());
            table.extend((values.len() as u32).to_le_bytes());
            keys.extend(format!("{k}\0").bytes());
            values.extend(format!("{v}\0").bytes());
        }
        let at = 20 + table.len();
        let mut b = b"\0PSF\x01\x01\0\0".to_vec();
        for n in [at, at + keys.len(), pairs.len()] {
            b.extend((n as u32).to_le_bytes());
        }
        [b, table, keys, values].concat()
    }

    fn record(name: &str, sector: u32, size: u32) -> Vec<u8> {
        let mut r = vec![0; 33];
        r[2..6].copy_from_slice(&sector.to_le_bytes());
        r[10..14].copy_from_slice(&size.to_le_bytes());
        r[32] = name.len() as u8;
        r.extend(name.bytes());
        r.resize(r.len().next_multiple_of(2), 0);
        r[0] = r.len() as u8;
        r
    }

    pub fn make_iso(id: &str) -> Vec<u8> {
        let sfo = make_sfo(&[("CATEGORY", "UG"), ("DISC_ID", id), ("TITLE", "Game")]);
        let mut v = vec![0; 24 * 2048];
        let mut put = |sector: usize, at: usize, d: &[u8]| v[sector * 2048 + at..][..d.len()].copy_from_slice(d);
        put(16, 1, b"CD001");
        put(16, 156, &record("\0", 18, 4096));
        put(18, 0, &[record("\0", 18, 4096), record("UMD_DATA.BIN;1", 17, 32)].concat());
        put(19, 0, &record("PSP_GAME", 21, 2048)); // in the folder's second sector
        put(21, 0, &[record("ICON0.PNG;1", 17, 1), record("PARAM.SFO;1", 22, sfo.len() as u32)].concat());
        put(22, 0, &sfo);
        v
    }

    pub fn make_cso(iso: &[u8], block: usize, shift: u32) -> Vec<u8> {
        let mut head = b"CISO\x18\0\0\0".to_vec();
        head.extend((iso.len() as u64).to_le_bytes());
        head.extend((block as u32).to_le_bytes());
        head.extend([1, shift as u8, 0, 0]);
        let start = head.len() + (iso.len().div_ceil(block) + 1) * 4;
        let (mut table, mut body): (Vec<u32>, Vec<u8>) = (vec![], vec![]);
        let pad = |body: &mut Vec<u8>| {
            while (start + body.len()) % (1 << shift) != 0 {
                body.push(0xaa);
            }
        };
        for (i, b) in iso.chunks(block).enumerate() {
            pad(&mut body);
            let plain = i % 3 == 1; // some blocks are stored as they are
            table.push(((start + body.len()) >> shift) as u32 | (plain as u32) << 31);
            if plain {
                body.extend(b);
            } else {
                let mut z = flate2::write::DeflateEncoder::new(vec![], flate2::Compression::default());
                z.write_all(b).unwrap();
                body.extend(z.finish().unwrap());
            }
        }
        pad(&mut body);
        table.push(((start + body.len()) >> shift) as u32);
        [head, table.iter().flat_map(|t| t.to_le_bytes()).collect(), body].concat()
    }

    fn id(v: Vec<u8>) -> Option<String> {
        disc_id(Cursor::new(v))
    }

    #[test]
    fn ids() {
        let iso = make_iso("UCES00422");
        assert_eq!(id(iso.clone()).as_deref(), Some("UCES00422"));
        for (block, shift) in [(2048, 0), (2048, 3), (16384, 0)] {
            assert_eq!(id(make_cso(&iso, block, shift)).as_deref(), Some("UCES00422"), "block {block}, shift {shift}");
        }
    }

    #[test]
    fn broken_images() {
        assert_eq!(id(vec![]), None);
        assert_eq!(id(vec![0; 40 * 2048]), None);
        assert_eq!(id(make_iso("homebrew")), None);
        let (iso, cso) = (make_iso("UCES00422"), make_cso(&make_iso("UCES00422"), 2048, 0));
        for cut in [30, 17 * 2048, 19 * 2048, 22 * 2048 + 10] {
            assert_eq!(id(iso[..cut].to_vec()), None, "cut at {cut}");
        }
        for cut in (0..cso.len()).step_by(7) {
            id(cso[..cut].to_vec()); // must not panic
        }
        let mut zero = cso.clone();
        zero[16..20].fill(0);
        assert_eq!(id(zero), None);
    }
}
