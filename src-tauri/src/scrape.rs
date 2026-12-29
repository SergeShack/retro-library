//! Box art and metadata from libretro, no account or API key needed.
//!
//! Covers: libretro-thumbnails (Named_Boxarts), the same source and matching
//! rules TortOS's own artscrape.c uses: fetch the catalog index once per system,
//! match exact name first, then normalized title, ranking by region tags.
//! PSP and 3DS games are first looked up by the serial inside the file, so their file names do not matter.
//! Metadata: libretro-database `metadat/` DAT files (genre, developer,
//! publisher, year, players; PlayStation also has descriptions).

use crate::scummvm;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

const THUMBS: &str = "https://thumbnails.libretro.com";
const MIRROR_RAW: &str = "https://raw.githubusercontent.com/libretro-thumbnails";
const MIRROR_API: &str = "https://api.github.com/repos/libretro-thumbnails";
const METADAT: &str = "https://raw.githubusercontent.com/libretro/libretro-database/master/metadat";
const SCUMMVM_DAT: &str = "https://raw.githubusercontent.com/libretro/libretro-database/master/dat/ScummVM.dat";
const CACHE_TTL_SECS: u64 = 7 * 24 * 3600;

/// TortOS shelf folder -> libretro catalogs, in the order to try (from artscrape.c).
pub fn catalogs(folder: &str) -> &'static [&'static str] {
    match folder {
        "Arcade" => &["FBNeo - Arcade Games"],
        "Neo Geo" => &["SNK - Neo Geo", "FBNeo - Arcade Games"],
        "NES" => &["Nintendo - Nintendo Entertainment System", "Nintendo - Family Computer Disk System"],
        "SNES" => &["Nintendo - Super Nintendo Entertainment System"],
        "PlayStation" => &["Sony - PlayStation"],
        "Nintendo 64" => &["Nintendo - Nintendo 64"],
        "Game Boy" => &["Nintendo - Game Boy"],
        "Game Boy Color" => &["Nintendo - Game Boy Color"],
        "Game Boy Advance" => &["Nintendo - Game Boy Advance"],
        "NDS" => &["Nintendo - Nintendo DS"],
        "PSP" => &["Sony - PlayStation Portable"],
        "3DS" => &["Nintendo - Nintendo 3DS"],
        "Genesis" => &["Sega - Mega Drive - Genesis", "Sega - Mega-CD - Sega CD", "Sega - 32X"],
        "Sega CD" => &["Sega - Mega-CD - Sega CD"],
        "32X" => &["Sega - 32X"],
        "Saturn" => &["Sega - Saturn"],
        "Dreamcast" => &["Sega - Dreamcast"],
        "Master System" => &["Sega - Master System - Mark III"],
        "Game Gear" => &["Sega - Game Gear"],
        "TurboGrafx-16" => &["NEC - PC Engine - TurboGrafx 16", "NEC - PC Engine CD - TurboGrafx-CD"],
        "Neo Geo Pocket" => &["SNK - Neo Geo Pocket"],
        "Neo Geo Pocket Color" => &["SNK - Neo Geo Pocket Color"],
        "Atari 2600" => &["Atari - 2600"],
        "ScummVM" => &[scummvm::CATALOG],
        _ => &[],
    }
}

// ---------- matching (a port of TortOS art_norm / art_tag_score) ----------

/// Title with every "(...)" tag removed (first closer wins, like the original),
/// lowercased, alphanumerics separated by single spaces.
pub fn norm(s: &str) -> String {
    let mut out = String::new();
    let mut sp = true;
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        if c == '(' {
            if let Some(i) = rest.find(')') {
                rest = &rest[i + 1..];
                if !sp {
                    out.push(' ');
                    sp = true;
                }
                continue;
            }
        }
        rest = &rest[c.len_utf8()..];
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            sp = false;
        } else if !sp {
            out.push(' ');
            sp = true;
        }
    }
    out.trim_end().to_string()
}

fn name_tags(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(a) = rest.find(['(', '[']) {
        let close = if rest[a..].starts_with('(') { ')' } else { ']' };
        let after = &rest[a + 1..];
        let Some(b) = after.find(close) else { break };
        for part in after[..b].split(',') {
            let t: String = part
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { ' ' })
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if t.is_empty() {
                continue;
            }
            // TOSEC writes "Disc 1 of 2"; Redump writes "Disc 1".
            let t = match t.split_once(" of ") {
                Some((d, _)) if d.starts_with("disc ") => d.to_string(),
                _ => t,
            };
            out.push(
                match t.as_str() {
                    "us" | "u" => "usa",
                    "eu" | "e" | "gb" | "uk" => "europe",
                    "jp" | "j" => "japan",
                    "world" => "usa",
                    "gdi disc" => "gdi",
                    "nod disc" => "nod",
                    x => x,
                }
                .to_string(),
            );
        }
        rest = &after[b + 1..];
    }
    out
}

const TAG_BAD: &[&str] = &["beta", "proto", "prototype", "sample", "demo", "alpha", "hack", "unl"];

/// Region dominates: shared tag +3, stray -1, bad-dump stray another -2, missing -2.
pub fn tag_score(want: &str, cand: &str) -> i32 {
    let w = name_tags(want);
    let c = name_tags(cand);
    let mut score = 0;
    for t in &c {
        if w.contains(t) {
            score += 3;
        } else {
            score -= 1;
            if TAG_BAD.contains(&t.as_str()) {
                score -= 2;
            }
        }
    }
    for t in &w {
        if !c.contains(t) {
            score -= 2;
        }
    }
    score
}

/// Looser keys, tried in order only when the stricter ones found nothing:
/// 1. TortOS's own rule (parenthesized tags dropped),
/// 2. also [bracketed] dump flags and a TOSEC " - (Disc 1 of 2)" tail,
/// 3. the same without spaces ("Sim City 2000" = "SimCity 2000"),
/// 4. only the title before " - " ("Vampire Savior - The Lord of Vampire").
fn match_keys(s: &str) -> [String; 4] {
    let k1 = norm(s);
    let no_brackets: String = {
        let mut out = String::new();
        let mut depth = 0;
        for c in s.chars() {
            match c {
                '[' => depth += 1,
                ']' if depth > 0 => depth -= 1,
                _ if depth == 0 => out.push(c),
                _ => {}
            }
        }
        out
    };
    let no_brackets = without_version(&no_brackets);
    let k2 = norm(&no_brackets);
    let k3 = compact(&k2);
    let head = no_brackets.split(" - ").next().unwrap_or(&no_brackets);
    let k4 = compact(&norm(head));
    [k1, k2, k3, k4]
}

/// Without spaces, and with "Five-0" the same as "Five-O".
fn compact(s: &str) -> String {
    s.chars().filter(|c| *c != ' ').map(|c| if c == '0' { 'o' } else { c }).collect()
}

/// "Soul Calibur v1.000 (1999)" without the "v1.000", which TOSEC puts outside the tags.
fn without_version(s: &str) -> String {
    let is_version = |w: &str| {
        let n = w.strip_prefix(['v', 'V']).unwrap_or(w);
        n.starts_with(|c: char| c.is_ascii_digit()) && n.contains('.') && n.chars().all(|c| c.is_ascii_digit() || c == '.')
    };
    s.split(' ').filter(|w| !is_version(w)).collect::<Vec<_>>().join(" ")
}

/// Exact name wins; otherwise the best-scoring candidate whose title matches
/// under the strictest key that finds anything.
pub fn best_match<'a, I: IntoIterator<Item = &'a String>>(base: &str, names: I) -> Option<&'a String> {
    match_up_to(4, base, names)
}

/// Is there a name that says the same as the file name, without the loosest key?
pub fn by_name<'a, I: IntoIterator<Item = &'a String>>(base: &str, names: I) -> Option<&'a String> {
    match_up_to(3, base, names)
}

/// The picked name and, after it, other releases of the same game, best first. libretro renames its
/// files now and then, so the first one may be gone.
pub fn with_others<'a>(name: &'a String, names: &'a [String]) -> Vec<&'a String> {
    let title = norm(name);
    let mut others: Vec<&String> = names.iter().filter(|n| *n != name && norm(n) == title).collect();
    others.sort_by_key(|n| std::cmp::Reverse(tag_score(name, n)));
    std::iter::once(name).chain(others).take(4).collect()
}

/// `known`: what the database calls the game with this serial. Other regions of the same title are
/// fine, the last loose key is not: it would take another game of the series. Then the file name.
pub fn find<'a, I: IntoIterator<Item = &'a String> + Clone>(known: &[String], base: &str, names: I) -> Option<&'a String> {
    let exact = known.iter().find_map(|k| {
        let file = thumb_file_name(k);
        names.clone().into_iter().find(|n| *n == k || **n == file)
    });
    exact
        .or_else(|| known.iter().find_map(|k| match_up_to(3, k, names.clone())))
        .or_else(|| best_match(base, names))
}

fn match_up_to<'a, I: IntoIterator<Item = &'a String>>(tiers: usize, base: &str, names: I) -> Option<&'a String> {
    let want = match_keys(base);
    let mut best: [Option<(&String, i32)>; 4] = [None; 4];
    for cand in names {
        if cand == base {
            return Some(cand);
        }
        let keys = match_keys(cand);
        for t in 0..tiers {
            if !want[t].is_empty() && keys[t] == want[t] {
                let sc = tag_score(base, cand);
                if best[t].map(|(_, b)| sc > b).unwrap_or(true) {
                    best[t] = Some((cand, sc));
                }
                break; // the strictest tier this candidate reaches
            }
        }
    }
    best.iter().flatten().next().map(|(c, _)| *c)
}

#[derive(Serialize, Clone)]
pub struct CatalogHit {
    pub remote: String,
    pub name: String,
    /// Picture on libretro's server, and on the GitHub mirror as a fallback.
    pub url: String,
    pub mirror_url: String,
}

/// Catalog entries whose title contains every word of `query`.
pub fn search(remote: &str, names: &[String], query: &str, limit: usize) -> Vec<CatalogHit> {
    let words: Vec<String> = norm(query).split(' ').filter(|w| !w.is_empty()).map(str::to_string).collect();
    let compact_q: String = words.concat();
    names
        .iter()
        .filter(|n| {
            let k = norm(n);
            words.iter().all(|w| k.contains(w.as_str())) || (!compact_q.is_empty() && k.replace(' ', "").contains(&compact_q))
        })
        .take(limit)
        .map(|n| {
            let file = format!("{}.png", enc_segment(&thumb_file_name(n)));
            CatalogHit {
                remote: remote.to_string(),
                name: n.clone(),
                url: format!("{THUMBS}/{}/Named_Boxarts/{file}", enc_segment(remote)),
                mirror_url: format!("{MIRROR_RAW}/{}/master/Named_Boxarts/{file}", remote.replace(' ', "_")),
            }
        })
        .collect()
}

/// libretro files covers under the game name with these characters replaced.
pub fn thumb_file_name(name: &str) -> String {
    name.chars().map(|c| if "&*/:`<>?\\|\"".contains(c) { '_' } else { c }).collect()
}

// ---------- parsing ----------

fn pct_decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s).decode_utf8_lossy().replace("&amp;", "&")
}

fn enc_segment(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
}

/// Cover names (without .png) from thumbnails.libretro.com's directory listing.
pub fn parse_listing(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find("href=\"") {
        rest = &rest[i + 6..];
        let Some(q) = rest.find('"') else { break };
        let href = &rest[..q];
        if let Some(stem) = href.strip_suffix(".png") {
            let name = pct_decode(stem.rsplit('/').next().unwrap_or(stem));
            out.push(name);
        }
        rest = &rest[q..];
    }
    out
}

/// Cover names from GitHub's tree JSON for the mirror repo.
pub fn parse_tree(json: &str) -> Vec<String> {
    #[derive(serde::Deserialize)]
    struct Tree {
        tree: Vec<Item>,
    }
    #[derive(serde::Deserialize)]
    struct Item {
        path: String,
    }
    serde_json::from_str::<Tree>(json)
        .map(|t| t.tree.into_iter().filter_map(|i| i.path.strip_suffix(".png").map(str::to_string)).collect())
        .unwrap_or_default()
}

#[derive(Debug, Default, Clone, Serialize, serde::Deserialize, PartialEq)]
pub struct Meta {
    pub genre: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub year: Option<String>,
    pub players: Option<String>,
    pub description: Option<String>,
}

impl Meta {
    fn set(&mut self, key: &str, val: String) {
        let v = Some(val);
        match key {
            "genre" => self.genre = v,
            "developer" => self.developer = v,
            "publisher" => self.publisher = v,
            "releaseyear" => self.year = v,
            "users" | "maxusers" => self.players = v,
            "description" => self.description = v,
            _ => {}
        }
    }
    fn merge(&mut self, o: &Meta) {
        macro_rules! m { ($($f:ident),*) => { $( if self.$f.is_none() { self.$f = o.$f.clone(); } )* } }
        m!(genre, developer, publisher, year, players, description);
    }
    pub fn is_empty(&self) -> bool {
        *self == Meta::default()
    }
}

/// clrmamepro DAT: `game ( name "..." | comment "..." ; key "value" ... )`.
pub fn parse_dat(text: &str, into: &mut HashMap<String, Meta>) {
    let mut name: Option<String> = None;
    let mut meta = Meta::default();
    let mut depth = 0i32;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with("game (") || l == "game (" {
            depth = 1;
            name = None;
            meta = Meta::default();
            continue;
        }
        if depth == 0 {
            continue;
        }
        if l == ")" {
            depth -= 1;
            if depth == 0 {
                if let Some(n) = name.take() {
                    into.entry(n).or_default().merge(&meta);
                }
            }
            continue;
        }
        if depth > 1 {
            continue;
        }
        if l.ends_with('(') {
            depth += 1; // nested rom ( ... ) block on several lines
            continue;
        }
        let Some((key, rest)) = l.split_once(char::is_whitespace) else { continue };
        let rest = rest.trim();
        let val = if let Some(v) = rest.strip_prefix('"') {
            match v.rfind('"') {
                Some(e) => v[..e].replace("\\\"", "\""),
                None => continue,
            }
        } else {
            rest.to_string()
        };
        if key == "name" || key == "comment" {
            if name.is_none() {
                name = Some(val);
            }
        } else if !val.is_empty() {
            meta.set(key, val);
        }
    }
}

/// "UCES-00422", "EP1063-NPEH00121_00-..." and "CTR-P-A9AP" in one form.
pub fn serial_key(s: &str) -> String {
    let s: String = s.chars().filter(|c| *c != '-').collect::<String>().to_uppercase();
    let psp = (0..s.len()).filter_map(|i| s.get(i..i + 9)).find(|w| crate::psp::is_id(w)).map(str::to_string);
    psp.unwrap_or(s)
}

/// Serial -> names, from a DAT.
fn parse_serials(text: &str, into: &mut HashMap<String, Vec<String>>) {
    let mut name = "";
    for l in text.lines().map(str::trim) {
        if let Some(n) = l.strip_prefix("name \"").and_then(|n| n.strip_suffix('"')) {
            name = n;
        } else if let Some(s) = l.strip_prefix("serial \"").and_then(|s| s.strip_suffix('"')) {
            for s in s.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                let names = into.entry(serial_key(s)).or_default();
                if !names.iter().any(|n| n == name) {
                    names.push(name.to_string());
                }
            }
        }
    }
}

// ---------- network ----------

pub fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent("RetroLibrary/0.1 (+https://github.com/libretro/libretro-thumbnails)")
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(60))
        .build()
        .expect("http client")
}

async fn get_text(c: &reqwest::Client, url: &str) -> Result<String, String> {
    let r = c.get(url).send().await.map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        return Err(format!("{url}: {}", r.status()));
    }
    r.text().await.map_err(|e| e.to_string())
}

fn cache_path(dir: &Path, remote: &str, kind: &str) -> PathBuf {
    dir.join(format!("{}.{kind}.json", remote.replace(' ', "_")))
}

fn read_cache<T: serde::de::DeserializeOwned>(p: &Path) -> Option<T> {
    let age = std::fs::metadata(p).ok()?.modified().ok()?.elapsed().ok()?;
    if age.as_secs() > CACHE_TTL_SECS {
        return None;
    }
    serde_json::from_slice(&std::fs::read(p).ok()?).ok()
}

fn write_cache<T: Serialize>(p: &Path, v: &T) {
    if let Ok(b) = serde_json::to_vec(v) {
        let _ = std::fs::write(p, b);
    }
}

/// Every cover name libretro has for a catalog. libretro's server first, the
/// GitHub mirror if it is down (it was, for hours, on 2026-11-26).
pub async fn cover_index(c: &reqwest::Client, cache: &Path, remote: &str) -> Result<Vec<String>, String> {
    let cp = cache_path(cache, remote, "covers");
    if let Some(v) = read_cache::<Vec<String>>(&cp) {
        return Ok(v);
    }
    let primary = get_text(c, &format!("{THUMBS}/{}/Named_Boxarts/", enc_segment(remote)))
        .await
        .map(|h| parse_listing(&h))
        .unwrap_or_default();
    let names = if primary.is_empty() {
        let repo = remote.replace(' ', "_");
        let json = get_text(c, &format!("{MIRROR_API}/{repo}/git/trees/master:Named_Boxarts")).await?;
        parse_tree(&json)
    } else {
        primary
    };
    if names.is_empty() {
        return Err(format!("libretro returned no cover list for \"{remote}\""));
    }
    write_cache(&cp, &names);
    Ok(names)
}

/// The same, asked again whatever the cache has.
pub async fn fresh_cover_index(c: &reqwest::Client, cache: &Path, remote: &str) -> Result<Vec<String>, String> {
    let _ = std::fs::remove_file(cache_path(cache, remote, "covers"));
    cover_index(c, cache, remote).await
}

/// ScummVM's name of a game -> what libretro calls it, plain titles first. "scumm:tentacle" is there as "tentacle" too,
/// if no other engine has a game of that name.
fn parse_scummvm(text: &str) -> HashMap<String, Vec<String>> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    let mut name = "";
    for l in text.lines().map(str::trim) {
        if let Some(n) = l.strip_prefix("name \"").and_then(|n| n.strip_suffix('"')) {
            name = n;
        } else if let Some(c) = l.strip_prefix("code \"").and_then(|c| c.strip_suffix('"')) {
            let names = map.entry(c.to_lowercase()).or_default();
            if !name.is_empty() && !names.iter().any(|n| n == name) {
                names.push(name.to_string());
            }
        }
    }
    let mut short: HashMap<String, Vec<String>> = HashMap::new();
    for code in map.keys() {
        if let Some((_, c)) = code.split_once(':') {
            short.entry(c.to_string()).or_default().push(code.clone());
        }
    }
    for (c, full) in short {
        if let ([one], false) = (&full[..], map.contains_key(&c)) {
            map.insert(c, map[one].clone());
        }
    }
    map.values_mut().for_each(|n| n.sort_by_key(|n| (n.contains(" ("), n.len())));
    map
}

/// ScummVM's ids of the games with this title, from the list of an earlier scrape.
pub fn scummvm_ids(cache: &Path, title: &str) -> Vec<String> {
    let text = std::fs::read(cache_path(cache, scummvm::CATALOG, "serials")).unwrap_or_default();
    let ids: HashMap<String, Vec<String>> = serde_json::from_slice(&text).unwrap_or_default();
    let title = norm(title);
    ids.into_iter().filter(|(_, names)| !title.is_empty() && names.iter().any(|n| norm(n) == title)).map(|(id, _)| id).collect()
}

/// Names by ScummVM's ids, and the info. Both come from one big file, so it is fetched once for the two.
async fn scummvm_index(c: &reqwest::Client, cache: &Path) -> Result<(HashMap<String, Vec<String>>, HashMap<String, Meta>), String> {
    let text = get_text(c, SCUMMVM_DAT).await?;
    let (ids, mut meta) = (parse_scummvm(&text), HashMap::new());
    parse_dat(&text, &mut meta);
    meta.retain(|_, m| !m.is_empty());
    write_cache(&cache_path(cache, scummvm::CATALOG, "serials"), &ids);
    write_cache(&cache_path(cache, scummvm::CATALOG, "meta"), &meta);
    Ok((ids, meta))
}

/// Names by serial, for the systems whose files tell their serial.
pub async fn serial_index(c: &reqwest::Client, cache: &Path, remote: &str) -> Result<HashMap<String, Vec<String>>, String> {
    if remote == scummvm::CATALOG {
        return match read_cache(&cache_path(cache, remote, "serials")) {
            Some(v) => Ok(v),
            None => scummvm_index(c, cache).await.map(|i| i.0),
        };
    }
    let dats: &[&str] = match remote {
        "Sony - PlayStation Portable" => &["redump/Sony - PlayStation Portable", "no-intro/Sony - PlayStation Portable", "no-intro/Sony - PlayStation Portable (PSN)"],
        "Nintendo - Nintendo 3DS" => &["no-intro/Nintendo - Nintendo 3DS", "no-intro/Nintendo - Nintendo 3DS (Digital)"],
        "Sony - PlayStation" => &["redump/Sony - PlayStation"],
        "Nintendo - Nintendo 64" => &["no-intro/Nintendo - Nintendo 64"],
        "Nintendo - Nintendo DS" => &["no-intro/Nintendo - Nintendo DS"],
        "Nintendo - Game Boy Advance" => &["no-intro/Nintendo - Game Boy Advance"],
        _ => return Ok(HashMap::new()),
    };
    let cp = cache_path(cache, remote, "serials");
    if let Some(v) = read_cache(&cp) {
        return Ok(v);
    }
    let mut map = HashMap::new();
    for dat in dats {
        parse_serials(&get_text(c, &format!("{METADAT}/{}.dat", enc_path(dat))).await?, &mut map);
    }
    write_cache(&cp, &map);
    Ok(map)
}

/// Metadata for a catalog, merged from every DAT libretro-database has for it.
pub async fn meta_index(c: &reqwest::Client, cache: &Path, remote: &str) -> HashMap<String, Meta> {
    let cp = cache_path(cache, remote, "meta");
    if let Some(v) = read_cache::<HashMap<String, Meta>>(&cp) {
        return v;
    }
    if remote == scummvm::CATALOG {
        return scummvm_index(c, cache).await.map(|i| i.1).unwrap_or_default();
    }
    let mut map = HashMap::new();
    let file = format!("{}.dat", enc_segment(remote));
    // Full per-system DAT (PlayStation has developer, year, description...).
    if let Ok(t) = get_text(c, &format!("{METADAT}/{file}")).await {
        parse_dat(&t, &mut map);
    }
    for field in ["genre", "developer", "publisher", "releaseyear", "maxusers"] {
        if let Ok(t) = get_text(c, &format!("{METADAT}/{field}/{file}")).await {
            parse_dat(&t, &mut map);
        }
    }
    map.retain(|_, m| !m.is_empty());
    write_cache(&cp, &map);
    map
}

pub async fn download_cover(c: &reqwest::Client, remote: &str, name: &str) -> Result<Vec<u8>, String> {
    let file = format!("{}.png", enc_segment(&thumb_file_name(name)));
    let bases = [
        format!("{THUMBS}/{}/", enc_segment(remote)),
        format!("{MIRROR_RAW}/{}/master/", remote.replace(' ', "_")),
    ];
    let mut last = String::new();
    for base in &bases {
        let mut url = format!("{base}Named_Boxarts/{file}");
        // libretro-thumbnails keeps duplicate covers as git symlinks; the GitHub raw
        // host answers those with the link's target ("Deep Fear (USA)(Unl).png")
        // instead of the picture, so follow it.
        for _hop in 0..3 {
            match c.get(&url).send().await {
                Ok(r) if r.status().is_success() => {
                    let b = r.bytes().await.map_err(|e| e.to_string())?;
                    if b.starts_with(b"\x89PNG") {
                        return Ok(b.to_vec());
                    }
                    match symlink_target(&b) {
                        Some(t) => {
                            url = format!("{base}{}", enc_path(&resolve("Named_Boxarts", &t)));
                            continue;
                        }
                        None => last = format!("{url}: not a PNG"),
                    }
                }
                Ok(r) => last = format!("{url}: {}", r.status()),
                Err(e) => last = e.to_string(),
            }
            break;
        }
    }
    Err(last)
}

/// A git symlink's content: a short relative path to another .png.
fn symlink_target(body: &[u8]) -> Option<String> {
    if body.len() > 512 {
        return None;
    }
    let t = std::str::from_utf8(body).ok()?.trim();
    if t.ends_with(".png") && !t.contains('\n') && !t.starts_with('/') && !t.contains("://") {
        Some(t.trim_start_matches("./").to_string())
    } else {
        None
    }
}

/// `target` relative to folder `dir`, with "." and ".." folded away.
fn resolve(dir: &str, target: &str) -> String {
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for seg in target.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

fn enc_path(p: &str) -> String {
    p.split('/').map(enc_segment).collect::<Vec<_>>().join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scummvm_ids() {
        let game = |n: &str, c: &str| format!("game (\n\tname \"{n}\"\n\treleaseyear \"1993\"\n\tcode \"{c}\"\n\trom ( name \"x.scummvm\" size 9 )\n)\n\n");
        let text = [game("Tentacle (CD)", "tentacle"), game("Tentacle", "tentacle"), game("Lost Tales", "cryomni3d:atlantis"), game("Fate", "atlantis"),
            game("Alone", "ags:alone"), game("One", "a:both"), game("Two", "b:both")].concat();
        let m = parse_scummvm(&text);
        assert_eq!(m["tentacle"], ["Tentacle", "Tentacle (CD)"]);
        assert_eq!((&m["atlantis"][0][..], &m["cryomni3d:atlantis"][0][..], &m["alone"][0][..]), ("Fate", "Lost Tales", "Alone"));
        assert!(!m.contains_key("both"));
        let mut meta = HashMap::new();
        parse_dat(&text, &mut meta);
        assert_eq!(meta["Fate"].year.as_deref(), Some("1993"));
    }

    #[test]
    fn normalizes_like_tortos() {
        assert_eq!(norm("Sonic The Hedgehog (USA, Europe, Brazil) (En)"), "sonic the hedgehog");
        assert_eq!(norm("Command & Conquer (USA) (Disc 1)"), "command conquer");
        assert_eq!(norm("Command _ Conquer (USA)"), "command conquer");
        assert_eq!(norm("(a (b) c)"), "c");
        assert_eq!(norm("Broken (tag"), "broken tag");
    }

    #[test]
    fn region_wins() {
        let names: Vec<String> = ["Contra (Japan)", "Contra (USA)", "Contra (USA) (Beta)", "Super Contra (USA)"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(best_match("Contra (USA) [!]", &names).unwrap(), "Contra (USA)");
        assert_eq!(best_match("Contra (Japan)", &names).unwrap(), "Contra (Japan)");
        assert!(best_match("Gradius (USA)", &names).is_none());
        let w: Vec<String> = vec!["Tetris (Japan)".into(), "Tetris (World) (Rev 1)".into()];
        assert_eq!(best_match("Tetris (USA)", &w).unwrap(), "Tetris (World) (Rev 1)");
    }

    #[test]
    fn looser_names() {
        let names: Vec<String> = [
            "Command _ Conquer (Disc 1) (USA)",
            "Command _ Conquer (Europe) (En,Fr,De) (Disc 1) (GDI)",
            "Command _ Conquer (Europe) (En,Fr,De) (Disc 2) (NOD)",
            "Command _ Conquer (USA) (Disc 1) (GDI Disc)",
            "SimCity 2000 (Europe)",
            "SimCity 2000 (USA)",
            "Vampire Savior (Japan)",
            "Vampire Hunter (Japan)",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let m = |b: &str| best_match(b, &names).map(|s| s.as_str());
        assert_eq!(
            m("Command & Conquer (1996)(Virgin Interactive Europe)(GB) - (Disc 1 of 2) [GDI]"),
            Some("Command _ Conquer (Europe) (En,Fr,De) (Disc 1) (GDI)")
        );
        assert_eq!(
            m("Command & Conquer (1996)(Virgin Interactive Europe)(GB) - (Disc 2 of 2) [NOD]"),
            Some("Command _ Conquer (Europe) (En,Fr,De) (Disc 2) (NOD)")
        );
        assert_eq!(m("Sim City 2000 (1995)(Sega)(EU)"), Some("SimCity 2000 (Europe)"));
        assert_eq!(m("Vampire Savior - The Lord of Vampire (Japan)"), Some("Vampire Savior (Japan)"));
        assert_eq!(m("Policenauts_SegaSat_D1"), None);
    }

    #[test]
    fn versions_and_zeros() {
        let names: Vec<String> = ["Soulcalibur (Japan)", "Soulcalibur (USA)", "Mortal Kombat Gold (USA)", "Ninja Five-O (USA)", "F-1 World Grand Prix (USA)", "Ultima VII (USA)"]
            .map(String::from).to_vec();
        let m = |b: &str| by_name(b, &names).map(|s| s.as_str());
        assert_eq!(m("Soul Calibur v1.000 (1999)(Namco)(US)[!][4S]"), Some("Soulcalibur (USA)"));
        assert_eq!(m("Mortal Kombat Gold v1.006 (1999)(Midway)(US)[!][6S]"), Some("Mortal Kombat Gold (USA)"));
        assert_eq!(m("Ninja Five-0 (USA)"), Some("Ninja Five-O (USA)"));
        assert_eq!(m("Ultima (USA)"), None);
        assert_eq!(without_version("Fifa 98 v2 1.5 V-Rally"), "Fifa 98 v2 V-Rally");
    }

    #[test]
    fn other_releases_when_a_file_is_gone() {
        let names: Vec<String> = ["Metroid - Zero Mission (Japan)", "Metroid - Zero Mission (USA, Australia)", "Metroid - Zero Mission (USA)", "Metroid Fusion (USA)"]
            .map(String::from).to_vec();
        assert_eq!(with_others(&names[2], &names), ["Metroid - Zero Mission (USA)", "Metroid - Zero Mission (USA, Australia)", "Metroid - Zero Mission (Japan)"]);
    }

    #[test]
    fn by_serial() {
        let mut m = HashMap::new();
        parse_serials("game (\n\tname \"Metal Gear Ac!d (USA)\"\n\tserial \"ULUS-10006\"\n\trom ( name \"x.iso\" serial \"ULUS-10006\" )\n)\n\
            game (\n\tname \"Cladun x2 (Europe)\"\n\tserial \"EP1063-NPEH00121_00-CLDN2GAMEX001000\"\n)\n\
            game (\n\tname \"Metroid (Europe)\"\n\tserial \"CTR-P-A9AP, CTR-P-A9AE\"\n)\n", &mut m);
        parse_serials("game (\n\tname \"Metal Gear Acid (USA)\"\n\tserial \"ULUS-10006\"\n)\n", &mut m);
        assert_eq!(m["ULUS10006"], ["Metal Gear Ac!d (USA)", "Metal Gear Acid (USA)"]);
        assert_eq!(m["NPEH00121"], ["Cladun x2 (Europe)"]);
        assert_eq!(m[&serial_key("CTR-P-A9AE")], ["Metroid (Europe)"]);

        let names: Vec<String> = ["God of War - Chains of Olympus (USA)", "God of War - Ghost of Sparta (USA)", "Metal Gear Ac!d (USA)", "Warriors, The (Europe)", "Command _ Conquer (USA)"]
            .map(String::from).to_vec();
        let f = |known: &str, base: &str| find(&[known.to_string()], base, &names).map(|s| s.as_str());
        assert_eq!(f("Metal Gear Ac!d (USA)", "Metal Gear Acid"), Some("Metal Gear Ac!d (USA)"));
        assert_eq!(f("Warriors, The (Europe)", "The Warriors"), Some("Warriors, The (Europe)"));
        assert_eq!(f("Command & Conquer (USA)", "cnc"), Some("Command _ Conquer (USA)"));
        assert_eq!(f("God of War - Ghost of Sparta (Europe) (En,Pl,Ru)", "GOW GoS"), Some("God of War - Ghost of Sparta (USA)"), "another region");
        assert_eq!(f("God of War - Betrayal (USA)", "gow"), None, "not another game of the series");
        assert_eq!(find(&[], "God of War - Ghost of Sparta (USA)", &names).unwrap(), "God of War - Ghost of Sparta (USA)");
    }

    #[test]
    fn searches() {
        let names: Vec<String> = vec!["Policenauts (Japan) (Disc 1)".into(), "SimCity 2000 (USA)".into(), "Police 911 (Japan)".into()];
        let h = search("Sega - Saturn", &names, "policenauts", 10);
        assert_eq!(h.len(), 1);
        assert!(h[0].url.ends_with("/Named_Boxarts/Policenauts%20%28Japan%29%20%28Disc%201%29.png"), "{}", h[0].url);
        assert_eq!(search("x", &names, "Sim City", 10)[0].name, "SimCity 2000 (USA)");
        assert_eq!(search("x", &names, "police", 10).len(), 2);
    }

    #[test]
    fn listings() {
        let html = r#"<a href="../">../</a><a href="Daytona%20USA%20%28USA%29.png">x</a>
            <a href="Command%20_%20Conquer%20(USA).png">y</a><a href="sub/">z</a>"#;
        assert_eq!(parse_listing(html), vec!["Daytona USA (USA)", "Command _ Conquer (USA)"]);
        let json = r#"{"sha":"x","tree":[{"path":"A (USA).png","type":"blob"},{"path":"readme.md"}],"truncated":false}"#;
        assert_eq!(parse_tree(json), vec!["A (USA)"]);
        assert_eq!(thumb_file_name("Command & Conquer: Red Alert?"), "Command _ Conquer_ Red Alert_");
        assert_eq!(symlink_target(b"Deep Fear (USA)(Unl).png").as_deref(), Some("Deep Fear (USA)(Unl).png"));
        assert_eq!(symlink_target(b"../Named_Boxarts/X.png").as_deref(), Some("../Named_Boxarts/X.png"));
        assert!(symlink_target(b"404: Not Found").is_none());
        assert_eq!(resolve("Named_Boxarts", "../Named_Snaps/A B.png"), "Named_Snaps/A B.png");
        assert_eq!(resolve("Named_Boxarts", "A.png"), "Named_Boxarts/A.png");
        assert_eq!(enc_path("Named_Boxarts/A B.png"), "Named%5FBoxarts/A%20B%2Epng");
    }

    #[test]
    fn dats() {
        let mut m = HashMap::new();
        parse_dat(
            r#"clrmamepro (
	name "Sony - PlayStation"
)

game (
	name "007: The World is Not Enough (USA)"
	description "Good afternoon, \"James\"."
	developer "Black Ops Entertainment"
	releaseyear "2000"
	users "1"
	rom (
		name "x.bin"
	)
)
game (
	comment "3 Ninjas Kick Back (USA)"
	genre "Platform"
	rom ( crc F2EE11F9 )
)
"#,
            &mut m,
        );
        parse_dat("game (\n\tcomment \"3 Ninjas Kick Back (USA)\"\n\tdeveloper \"Malibu\"\n)\n", &mut m);
        let a = &m["007: The World is Not Enough (USA)"];
        assert_eq!(a.developer.as_deref(), Some("Black Ops Entertainment"));
        assert_eq!(a.description.as_deref(), Some("Good afternoon, \"James\"."));
        assert_eq!(a.players.as_deref(), Some("1"));
        let b = &m["3 Ninjas Kick Back (USA)"];
        assert_eq!((b.genre.as_deref(), b.developer.as_deref()), (Some("Platform"), Some("Malibu")));
        assert_eq!(m.len(), 2);
    }

    /// Hits the network: `cargo test -- --ignored scrape_live`
    #[tokio::test]
    #[ignore]
    async fn scrape_live() {
        let c = client();
        let png = download_cover(&c, "Sega - Saturn", "Daytona USA (USA)").await.unwrap();
        assert!(png.len() > 1000);
        // A git symlink on the mirror.
        let png = download_cover(&c, "Sega - Saturn", "Deep Fear (USA) (Disc 1)").await.unwrap();
        assert!(png.len() > 100_000);
        let dir = std::env::temp_dir().join("rl-scrape-cache");
        std::fs::create_dir_all(&dir).unwrap();
        let atari = catalogs("Atari 2600")[0];
        let covers = cover_index(&c, &dir, atari).await.unwrap();
        let m = meta_index(&c, &dir, atari).await;
        for game in ["Pitfall! (USA)", "Adventure (USA)", "Pitfall! (1982) (Activision) [!]"] {
            let name = best_match(game, &covers).unwrap();
            assert!(download_cover(&c, atari, name).await.unwrap().len() > 1000);
            assert!(m[best_match(game, m.keys()).unwrap()].genre.is_some(), "{game}");
        }
        let m = meta_index(&c, &dir, "Nintendo - Super Nintendo Entertainment System").await;
        let ct = &m[best_match("Chrono Trigger (USA)", m.keys()).unwrap()];
        assert_eq!(ct.year.as_deref(), Some("1995"));
        assert!(ct.genre.is_some() && ct.developer.is_some());
        let ps = meta_index(&c, &dir, "Sony - PlayStation").await;
        let ff = &ps[best_match("Final Fantasy VII (USA) (Disc 1)", ps.keys()).unwrap()];
        assert!(ff.description.is_some(), "{ff:?}");
    }
}
