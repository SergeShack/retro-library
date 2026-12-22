//! CloneCD images (.ccd, .img, .sub) described as a .cue. The .img already is every sector of the
//! disc one after another, so only the sheet has to be written. The .ccd says where the tracks start;
//! where the pause before a track starts is often only in the subchannel data (.sub).

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const SECTOR: u64 = 2352;
/// Subchannel data of one sector: 12 bytes each of P, Q, R…W.
const SUB: u64 = 96;

type Section = HashMap<String, String>;

/// Sections and keys in upper case.
fn sections(text: &str) -> HashMap<String, Section> {
    let mut out: HashMap<String, Section> = HashMap::new();
    let mut name = String::new();
    for l in text.lines().map(str::trim) {
        if let Some(n) = l.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            name = n.trim().to_uppercase();
        } else if let Some((k, v)) = l.split_once('=') {
            out.entry(name.clone()).or_default().insert(k.trim().to_uppercase(), v.trim().to_string());
        }
    }
    out
}

fn number(s: &Section, key: &str) -> Option<i64> {
    let v = s.get(key)?.to_lowercase();
    match v.strip_prefix("0x") {
        Some(hex) => i64::from_str_radix(hex, 16).ok(),
        None => v.parse().ok(),
    }
}

/// Track and index of a Q channel that tells the position; None if it tells something else or is damaged.
fn position(q: &[u8]) -> Option<(u64, u64)> {
    let crc = q[..10].iter().fold(0u16, |crc, b| {
        (0..8).fold(crc ^ (*b as u16) << 8, |c, _| if c & 0x8000 != 0 { c << 1 ^ 0x1021 } else { c << 1 })
    });
    let bcd = |b: u8| (b >> 4) as u64 * 10 + (b & 15) as u64;
    (q[0] & 15 == 1 && !crc == u16::from_be_bytes([q[10], q[11]])).then(|| (bcd(q[1]), bcd(q[2])))
}

/// Where the pause before `track` starts, looking back from its start.
fn pause(sub: &mut std::fs::File, track: u64, start: u64, before: u64) -> std::io::Result<Option<u64>> {
    let (mut found, mut end) = (None, start);
    while end > before {
        let from = end.saturating_sub(750).max(before);
        let mut buf = vec![0; ((end - from) * SUB) as usize];
        sub.seek(SeekFrom::Start(from * SUB))?;
        sub.read_exact(&mut buf)?;
        for (i, s) in buf.chunks(SUB as usize).enumerate().rev() {
            match position(&s[12..24]) {
                Some(p) if p == (track, 0) => found = Some(from + i as u64),
                Some(_) => return Ok(found),
                None => {}
            }
        }
        end = from;
    }
    Ok(found)
}

/// The .cue for an image, with `bin_name` as its only file. `msf` writes a sector number as a time.
pub fn sheet(ccd: &str, img: &Path, sub: Option<&Path>, bin_name: &str, msf: fn(u64) -> String) -> Result<String, String> {
    let all = sections(ccd);
    let none = Section::new();
    let disc = all.get("DISC").ok_or("its .ccd cannot be read")?;
    if number(disc, "SESSIONS").is_some_and(|n| n != 1) {
        return Err("discs with several sessions cannot be converted".into());
    }
    if number(disc, "DATATRACKSSCRAMBLED").is_some_and(|n| n != 0) {
        return Err("its data is scrambled".into());
    }
    let mut data = std::fs::File::open(img).map_err(|e| e.to_string())?;
    let sectors = data.metadata().map_err(|e| e.to_string())?.len() / SECTOR;
    let mut starts = Vec::new();
    for (_, e) in all.iter().filter(|(name, _)| name.starts_with("ENTRY ")) {
        let (Some(point), Some(at)) = (number(e, "POINT"), number(e, "PLBA")) else { return Err("its .ccd cannot be read".into()) };
        match point {
            1..=99 => starts.push((point as u64, u64::try_from(at).map_err(|_| "its .ccd cannot be read")?, number(e, "CONTROL").unwrap_or(0))),
            0xa2 if at > sectors as i64 => return Err("its .img is damaged: it is shorter than the disc".into()),
            _ => {}
        }
    }
    starts.sort();
    if starts.is_empty() || starts.windows(2).any(|w| w[0].1 >= w[1].1 || w[0].0 == w[1].0) || starts.iter().any(|t| t.1 >= sectors) {
        return Err("the tracks in its .ccd are wrong".into());
    }
    // Subchannel data of another length does not belong to this image.
    let mut sub = sub.and_then(|p| std::fs::File::open(p).ok()).filter(|f| f.metadata().is_ok_and(|m| m.len() == sectors * SUB));

    let mut text = String::new();
    if let Some(c) = disc.get("CATALOG").filter(|c| c.len() == 13) {
        text += &format!("CATALOG {c}\r\n");
    }
    text += &format!("FILE \"{bin_name}\" BINARY\r\n");
    let mut before = 0;
    for (n, (track, start, control)) in starts.into_iter().enumerate() {
        let more = all.get(&format!("TRACK {track}")).unwrap_or(&none);
        let kind = if control & 4 == 0 {
            "AUDIO"
        } else {
            let mut head = [0; 16];
            data.seek(SeekFrom::Start(start * SECTOR)).and_then(|_| data.read_exact(&mut head)).map_err(|e| e.to_string())?;
            match (head[..12] == super::discs::SYNC, head[15]) {
                (true, 1) => "MODE1/2352",
                (true, 2) => "MODE2/2352",
                _ => return Err(format!("track {track} is not raw data")),
            }
        };
        text += &format!("  TRACK {track:02} {kind}\r\n");
        let flags: String = [(2, " DCP"), (8, " 4CH"), (1, " PRE")].iter().filter(|(bit, _)| control & bit != 0 && (kind == "AUDIO" || *bit == 2)).map(|f| f.1).collect();
        if !flags.is_empty() {
            text += &format!("    FLAGS{flags}\r\n");
        }
        if let Some(i) = more.get("ISRC").filter(|i| i.len() == 12) {
            text += &format!("    ISRC {i}\r\n");
        }
        let pause = if n == 0 {
            (start > 0).then_some(0)
        } else {
            let written = number(more, "INDEX 0").and_then(|at| u64::try_from(at).ok()).filter(|at| (before + 1..start).contains(at));
            match (written, &mut sub) {
                (None, Some(f)) => pause(f, track, start, before + 1).map_err(|e| e.to_string())?,
                _ => written,
            }
        };
        if let Some(at) = pause {
            text += &format!("    INDEX 00 {}\r\n", msf(at));
        }
        text += &format!("    INDEX 01 {}\r\n", msf(start));
        before = start;
    }
    Ok(text)
}
