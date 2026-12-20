//! Nintendo 3DS files: which title a file holds, and whether it is encrypted.
//!
//! Azahar keeps saves by the game's 64-bit title id, not by file name, so the id is read from
//! the file itself: .3ds/.cci (NCSD), .cxi (NCCH), .cia, and Azahar's compressed .z* versions.

use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;

/// Everything needed sits near the start: for compressed files only this much is unpacked.
const PREFIX: u64 = 1 << 20;

#[derive(Debug, PartialEq, Clone)]
pub struct Title {
    /// 16 upper-case hex digits, as Azahar names its save states.
    pub id: String,
    /// Azahar refuses encrypted games.
    pub encrypted: bool,
    /// "CTR-P-A9AP", as in the libretro database; not readable in some encrypted files.
    pub product: Option<String>,
}

pub fn read(path: &Path) -> Option<Title> {
    parse(&mut std::fs::File::open(path).ok()?)
}

fn bytes<const N: usize>(r: &mut (impl Read + Seek), at: u64) -> Option<[u8; N]> {
    let mut b = [0; N];
    r.seek(SeekFrom::Start(at)).ok()?;
    r.read_exact(&mut b).ok()?;
    Some(b)
}

fn le32(r: &mut (impl Read + Seek), at: u64) -> Option<u64> {
    bytes(r, at).map(|b| u32::from_le_bytes(b) as u64)
}

fn title(id: u64, encrypted: bool) -> Option<Title> {
    (id >> 48 == 4).then(|| Title { id: format!("{id:016X}"), encrypted, product: None })
}

pub fn parse(r: &mut (impl Read + Seek)) -> Option<Title> {
    if &bytes::<4>(r, 0)? == b"Z3DS" {
        // magic, inner magic, version, reserved, header size (u16), metadata size (u32), ...
        let start = u16::from_le_bytes(bytes(r, 10)?) as u64 + le32(r, 12)?;
        r.seek(SeekFrom::Start(start)).ok()?;
        let mut head = Vec::new();
        // Seekable zstd is a row of independent frames.
        while (head.len() as u64) < PREFIX {
            let Ok(mut frame) = ruzstd::decoding::StreamingDecoder::new(&mut *r) else { break };
            let left = PREFIX - head.len() as u64;
            if !matches!(frame.by_ref().take(left).read_to_end(&mut head), Ok(n) if n > 0) {
                break;
            }
        }
        return plain(&mut Cursor::new(head));
    }
    plain(r)
}

fn plain(r: &mut (impl Read + Seek)) -> Option<Title> {
    match &bytes::<4>(r, 0x100)? {
        b"NCCH" => ncch(r, 0),
        b"NCSD" => {
            let first = le32(r, 0x120)? * 0x200;
            ncch(r, first).or_else(|| title(u64::from_le_bytes(bytes(r, 0x108)?), true))
        }
        _ => cia(r),
    }
}

/// The id and the "no encryption" flag of an NCCH container.
fn ncch(r: &mut (impl Read + Seek), at: u64) -> Option<Title> {
    if &bytes::<4>(r, at + 0x100)? != b"NCCH" {
        return None;
    }
    let [flags] = bytes(r, at + 0x18f)?;
    let code: [u8; 16] = bytes(r, at + 0x150)?;
    let code = code.split(|b| *b == 0).next().and_then(|c| std::str::from_utf8(c).ok()).filter(|c| c.len() == 10);
    title(u64::from_le_bytes(bytes(r, at + 0x118)?), flags & 4 == 0).map(|t| Title { product: code.map(str::to_string), ..t })
}

/// Header, certificates, ticket, TMD and contents, each aligned to 64 bytes. The TMD is never encrypted.
fn cia(r: &mut (impl Read + Seek)) -> Option<Title> {
    let align = |v: u64| v.div_ceil(64) * 64;
    let header = le32(r, 0)?;
    if header != 0x2020 {
        return None;
    }
    let (cert, ticket, tmd) = (le32(r, 8)?, le32(r, 12)?, le32(r, 16)?);
    let tmd_at = align(header) + align(cert) + align(ticket);
    // The signature in front of the TMD depends on its type.
    let signature = match u32::from_be_bytes(bytes(r, tmd_at)?) {
        0x10000 | 0x10003 => 0x240,
        0x10001 | 0x10004 => 0x140,
        0x10002 | 0x10005 => 0x80,
        _ => return None,
    };
    let id = u64::from_be_bytes(bytes(r, tmd_at + signature + 0x4c)?);
    let inner = ncch(r, tmd_at + align(tmd));
    let open = inner.as_ref().is_some_and(|t| !t.encrypted);
    title(id, !open).map(|t| Title { product: inner.and_then(|i| i.product), ..t })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const ID: u64 = 0x0004_0000_001B_FB00;

    pub fn make_ncch(id: u64, encrypted: bool) -> Vec<u8> {
        let mut v = vec![0; 0x200];
        v[0x100..0x104].copy_from_slice(b"NCCH");
        v[0x118..0x120].copy_from_slice(&id.to_le_bytes());
        v[0x150..0x15a].copy_from_slice(b"CTR-P-A9AP");
        v[0x18f] = if encrypted { 0 } else { 4 };
        v
    }

    pub fn make_cia(id: u64, content: &[u8]) -> Vec<u8> {
        let mut v = vec![0; 0x2040];
        for (at, n) in [(0, 0x2020u32), (8, 0xa00), (12, 0x350), (16, 0xb34)] {
            v[at..at + 4].copy_from_slice(&n.to_le_bytes());
        }
        let tmd = 0x2040 + 0xa00 + 0x380;
        v.resize(tmd + 0xb40, 0);
        v[tmd..tmd + 4].copy_from_slice(&0x10004u32.to_be_bytes());
        v[tmd + 0x18c..tmd + 0x194].copy_from_slice(&id.to_be_bytes());
        v.extend(content);
        v
    }

    fn make_cci(id: u64, encrypted: bool) -> Vec<u8> {
        let mut v = vec![0; 0x4000];
        v[0x100..0x104].copy_from_slice(b"NCSD");
        v[0x108..0x110].copy_from_slice(&id.to_le_bytes());
        v[0x120..0x124].copy_from_slice(&0x20u32.to_le_bytes());
        v.extend(make_ncch(id, encrypted));
        v
    }

    /// Azahar's compressed container: several zstd frames behind a header and metadata.
    fn make_z3ds(data: &[u8], frame: usize) -> Vec<u8> {
        let mut v = b"Z3DSCIA\0\x01\0\x20\0\x05\0\0\0".to_vec();
        v.resize(0x20, 0);
        v.extend(b"\x01meta");
        for part in data.chunks(frame) {
            v.extend(ruzstd::encoding::compress_to_vec(part, ruzstd::encoding::CompressionLevel::Uncompressed));
        }
        v
    }

    fn p(v: Vec<u8>) -> Option<Title> {
        parse(&mut Cursor::new(v))
    }
    fn t(encrypted: bool) -> Option<Title> {
        Some(Title { id: "00040000001BFB00".into(), encrypted, product: Some("CTR-P-A9AP".into()) })
    }

    #[test]
    fn title_of_each_format() {
        for enc in [false, true] {
            assert_eq!(p(make_ncch(ID, enc)), t(enc));
            assert_eq!(p(make_cci(ID, enc)), t(enc));
            assert_eq!(p(make_cia(ID, &make_ncch(ID, enc))), t(enc));
            assert_eq!(p(make_z3ds(&make_cia(ID, &make_ncch(ID, enc)), 0x1000)), t(enc));
            assert_eq!(p(make_z3ds(&make_cci(ID, enc), 0x10000)), t(enc));
        }
        // Content under the title key: not even the NCCH header can be read.
        assert_eq!(p(make_cia(ID, &[0x5a; 0x200])), t(true).map(|t| Title { product: None, ..t }));
    }

    #[test]
    fn not_a_game() {
        assert_eq!(p(vec![]), None);
        assert_eq!(p(vec![0; 0x300]), None);
        assert_eq!(p(b"Z3DS".to_vec()), None);
        assert_eq!(p(make_ncch(0x1234, false)), None, "not a 3DS title id");
        let mut cut = make_cia(ID, &[]);
        cut.truncate(0x2d00);
        assert_eq!(p(cut), None);
        // A 3D Studio model also ends in .3ds.
        assert_eq!(p([b"MM".to_vec(), vec![7; 0x400]].concat()), None);
    }
}
