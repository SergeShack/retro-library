//! Game manuals (PDF) from ScreenScraper.
//!
//! A game is looked up with `jeuInfos.php` by file name, size and, for files small enough to read
//! quickly, CRC32; the PDF is one of its media (type `manuel`), picked by the region in the file name.
//! The developer id and password are the user's own and live in `screenscraper.json` in the data
//! folder, never in the code. They also travel inside the media URLs ScreenScraper returns, so no
//! URL is ever put into an error or the log.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const BASE: &str = "https://api.screenscraper.fr/api2";
const SOFTNAME: &str = "RetroLibrary";
/// Files up to this size are hashed: cartridges and zipped ROMs. Disc images go by name and size.
const HASH_LIMIT: u64 = 64 * 1024 * 1024;
pub const CREDS_FILE: &str = "screenscraper.json";
/// Next to the ROM: `<folder>/manuals/<file name>.pdf`. The scan skips this folder.
pub const DIR: &str = "manuals";

#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Creds {
    pub dev_id: String,
    pub dev_password: String,
    /// The user's own ScreenScraper account: optional, gives more requests a day.
    pub user: String,
    pub password: String,
}

impl Creds {
    pub fn load(data_dir: &Path) -> Creds {
        std::fs::read(data_dir.join(CREDS_FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(data_dir.join(CREDS_FILE), json).map_err(|e| e.to_string())
    }
    pub fn ready(&self) -> bool {
        !self.dev_id.trim().is_empty() && !self.dev_password.is_empty()
    }
}

/// What the settings dialog shows: never the passwords themselves.
#[derive(Serialize, Deserialize, Default, Debug)]
pub struct CredsView {
    pub dev_id: String,
    pub has_dev_password: bool,
    pub user: String,
    pub has_password: bool,
}

impl From<&Creds> for CredsView {
    fn from(c: &Creds) -> Self {
        CredsView { dev_id: c.dev_id.clone(), has_dev_password: !c.dev_password.is_empty(), user: c.user.clone(), has_password: !c.password.is_empty() }
    }
}

/// ScreenScraper system id of a library system.
pub fn system_id(folder: &str) -> Option<u32> {
    Some(match folder {
        "Genesis" => 1,
        "Master System" => 2,
        "NES" => 3,
        "SNES" => 4,
        "Game Boy" => 9,
        "Game Boy Color" => 10,
        "Game Boy Advance" => 12,
        "Nintendo 64" => 14,
        "NDS" => 15,
        "3DS" => 17,
        "32X" => 19,
        "Sega CD" => 20,
        "Game Gear" => 21,
        "Saturn" => 22,
        "Dreamcast" => 23,
        "Neo Geo Pocket" => 25,
        "Atari 2600" => 26,
        "ScummVM" => 123,
        "TurboGrafx-16" => 31,
        "PlayStation" => 57,
        "PSP" => 61,
        "Arcade" => 75,
        "Neo Geo Pocket Color" => 82,
        "Neo Geo" => 142,
        "Pico-8" => 234,
        _ => return None,
    })
}

/// ScreenScraper regions to try, best first: the one in the file name, then English ones, then any.
pub fn regions(file_name: &str) -> Vec<&'static str> {
    let lower = file_name.to_lowercase();
    let mut out = Vec::new();
    let tags: &[(&[&str], &str)] = &[
        (&["(usa", "(us)", "(u)", ", usa"], "us"),
        (&["(europe", "(eu)", "(e)", ", europe"], "eu"),
        (&["(world"], "wor"),
        (&["(japan", "(jp)", "(j)", ", japan"], "jp"),
        (&["(uk", "(gb)"], "uk"),
        (&["(france", "(fr)", "(f)"], "fr"),
        (&["(germany", "(de)", "(g)"], "de"),
        (&["(spain", "(es)", "(s)"], "sp"),
        (&["(italy", "(it)", "(i)"], "it"),
    ];
    for (marks, region) in tags {
        if marks.iter().any(|m| lower.contains(m)) {
            out.push(*region);
        }
    }
    for r in ["us", "wor", "eu", "uk", "ss"] {
        if !out.contains(&r) {
            out.push(r);
        }
    }
    out
}

#[derive(Deserialize, Debug, Clone)]
pub struct Media {
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub region: Option<String>,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub format: Option<String>,
}

/// The manual to download among a game's media.
pub fn pick_manual<'a>(medias: &'a [Media], file_name: &str) -> Option<&'a Media> {
    let manuals: Vec<&Media> = medias
        .iter()
        .filter(|m| m.kind == "manuel" && !m.url.is_empty() && m.format.as_deref().is_none_or(|f| f.eq_ignore_ascii_case("pdf")))
        .collect();
    for r in regions(file_name) {
        if let Some(m) = manuals.iter().find(|m| m.region.as_deref() == Some(r)) {
            return Some(m);
        }
    }
    manuals.first().copied()
}

/// What a lookup ends in, other than a manual.
#[derive(Debug, PartialEq)]
pub enum Miss {
    /// ScreenScraper does not know the game.
    NoGame,
    /// It knows the game, it has no manual for it.
    NoManual(String),
    /// Stop asking: wrong credentials, quota used up, the API closed.
    Fatal(String),
    /// This game failed; the next may work.
    Error(String),
}

/// Meaning of ScreenScraper's HTTP status codes (from its API documentation).
pub fn status_miss(code: u16, body: &str) -> Miss {
    let body = body.trim();
    match code {
        404 => Miss::NoGame,
        400 => Miss::Error(format!("ScreenScraper refused the request: {}", short(body))),
        401 => Miss::Fatal("ScreenScraper is closed to apps of non-members right now (server busy). Try later.".into()),
        403 => Miss::Fatal("ScreenScraper did not accept the developer id or password. Check them in Setup.".into()),
        423 => Miss::Fatal("The ScreenScraper API is closed right now. Try later.".into()),
        426 => Miss::Fatal("ScreenScraper blocked this app version.".into()),
        429 => Miss::Fatal("ScreenScraper says too many requests at once. Try again in a minute.".into()),
        430 => Miss::Fatal("The ScreenScraper request quota for today is used up.".into()),
        431 => Miss::Fatal("ScreenScraper says too many games were not found today. Try again tomorrow.".into()),
        _ => Miss::Error(format!("ScreenScraper answered {code}: {}", short(body))),
    }
}

fn short(s: &str) -> String {
    let s: String = s.chars().take(160).collect();
    if s.is_empty() { "no details".into() } else { s }
}

#[derive(Deserialize)]
struct Answer {
    response: Response,
}
#[derive(Deserialize)]
struct Response {
    jeu: Jeu,
}
#[derive(Deserialize)]
struct Jeu {
    #[serde(default)]
    id: serde_json::Value,
    #[serde(default)]
    medias: Vec<Media>,
}

/// The game's media from a `jeuInfos.php` answer, and its ScreenScraper id.
pub fn parse_game(json: &str) -> Result<(String, Vec<Media>), String> {
    // ScreenScraper sometimes leaves a comma before a closing brace.
    let fixed = json.replace("],\n\t\t}", "]\n\t\t}");
    let a: Answer = serde_json::from_str(&fixed).map_err(|e| format!("ScreenScraper sent an answer that cannot be read ({e})"))?;
    let id = match a.response.jeu.id {
        serde_json::Value::String(s) => s,
        v => v.to_string(),
    };
    Ok((id, a.response.jeu.medias))
}

pub fn crc32(path: &Path) -> Option<String> {
    use std::io::Read;
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() == 0 || meta.len() > HASH_LIMIT {
        return None;
    }
    let mut f = std::fs::File::open(path).ok()?;
    let mut crc = flate2::Crc::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        crc.update(&buf[..n]);
    }
    Some(format!("{:08X}", crc.sum()))
}

pub struct Lookup<'a> {
    pub file_name: &'a str,
    pub size: u64,
    pub crc: Option<String>,
    pub system: Option<u32>,
}

pub fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(format!("{SOFTNAME}/{}", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(120))
        .build()
        .expect("http client")
}

/// The query of a `jeuInfos.php` request, credentials included.
pub fn query(creds: &Creds, l: &Lookup) -> Vec<(&'static str, String)> {
    let mut q = vec![
        ("devid", creds.dev_id.trim().to_string()),
        ("devpassword", creds.dev_password.clone()),
        ("softname", SOFTNAME.to_string()),
        ("output", "json".to_string()),
        ("romtype", "rom".to_string()),
        ("romnom", l.file_name.to_string()),
        ("romtaille", l.size.to_string()),
    ];
    if !creds.user.trim().is_empty() {
        q.push(("ssid", creds.user.trim().to_string()));
        q.push(("sspassword", creds.password.clone()));
    }
    if let Some(crc) = &l.crc {
        q.push(("crc", crc.clone()));
    }
    if let Some(s) = l.system {
        q.push(("systemeid", s.to_string()));
    }
    q
}

/// `without_url`: the URL carries the passwords.
fn net(e: reqwest::Error) -> Miss {
    Miss::Error(format!("Network error: {}", e.without_url()))
}

/// Everything ScreenScraper has for one game.
async fn medias(c: &reqwest::Client, base: &str, creds: &Creds, l: &Lookup<'_>) -> Result<Vec<Media>, Miss> {
    let r = c.get(format!("{base}/jeuInfos.php")).query(&query(creds, l)).send().await.map_err(net)?;
    let code = r.status().as_u16();
    let body = r.text().await.map_err(net)?;
    if code != 200 {
        return Err(status_miss(code, &body));
    }
    if !body.trim_start().starts_with('{') {
        // Some refusals come as plain text with 200.
        return Err(if body.contains("non trouv") { Miss::NoGame } else { Miss::Error(format!("ScreenScraper: {}", short(&body))) });
    }
    parse_game(&body).map(|(_, m)| m).map_err(Miss::Error)
}

/// The front of the box, or else the title screen: many homebrew games never had a box.
pub fn pick_cover<'a>(medias: &'a [Media], file_name: &str) -> Option<&'a Media> {
    ["box-2D", "sstitle", "ss"].iter().find_map(|kind| {
        let all: Vec<&Media> = medias.iter().filter(|m| m.kind == *kind && !m.url.is_empty()).collect();
        let best = regions(file_name).into_iter().find_map(|r| all.iter().find(|m| m.region.as_deref() == Some(r)));
        best.or(all.first()).copied()
    })
}

/// Finds and downloads the cover of one game. None if there is no picture of it.
pub async fn fetch_cover(c: &reqwest::Client, base: &str, creds: &Creds, l: &Lookup<'_>) -> Result<Option<Vec<u8>>, Miss> {
    let medias = match medias(c, base, creds, l).await {
        Err(Miss::NoGame) => return Ok(None),
        m => m?,
    };
    let Some(m) = pick_cover(&medias, l.file_name) else { return Ok(None) };
    let r = c.get(&m.url).send().await.map_err(net)?;
    if !r.status().is_success() {
        let code = r.status().as_u16();
        return match status_miss(code, &r.text().await.unwrap_or_default()) {
            Miss::NoGame => Ok(None),
            m => Err(m),
        };
    }
    let data = r.bytes().await.map_err(net)?.to_vec();
    Ok(image::guess_format(&data).is_ok().then_some(data))
}

/// Finds and downloads the manual of one game. Returns the PDF.
pub async fn fetch(c: &reqwest::Client, base: &str, creds: &Creds, l: &Lookup<'_>) -> Result<Vec<u8>, Miss> {
    let medias = medias(c, base, creds, l).await?;
    let Some(m) = pick_manual(&medias, l.file_name) else {
        return Err(Miss::NoManual(String::new()));
    };
    let r = c.get(&m.url).send().await.map_err(net)?;
    let code = r.status().as_u16();
    if code != 200 {
        let body = r.text().await.unwrap_or_default();
        return Err(match status_miss(code, &body) {
            Miss::NoGame => Miss::NoManual("the manual file is missing on ScreenScraper".into()),
            m => m,
        });
    }
    let pdf = r.bytes().await.map_err(net)?.to_vec();
    if !pdf.starts_with(b"%PDF") {
        return Err(Miss::Error("ScreenScraper did not send a PDF".into()));
    }
    Ok(pdf)
}

/// Where the manual of a ROM goes: `manuals/` next to it, or the data folder if that cannot be written.
pub fn target(rom: &Path, data_dir: &Path, system: &str) -> Vec<PathBuf> {
    let stem = rom.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "manual".into());
    let mut out = Vec::new();
    if let Some(dir) = rom.parent() {
        out.push(dir.join(DIR).join(format!("{stem}.pdf")));
    }
    out.push(data_dir.join(DIR).join(if system.is_empty() { "unknown" } else { system }).join(format!("{stem}.pdf")));
    out
}

/// Writes the PDF to the first place that takes it.
pub fn store(pdf: &[u8], places: &[PathBuf]) -> Result<PathBuf, String> {
    let mut last = String::from("nowhere to save it");
    for p in places {
        let ok = p.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(p, pdf));
        match ok {
            Ok(()) => return Ok(p.clone()),
            Err(e) => last = format!("{}: {e}", p.display()),
        }
    }
    Err(last)
}

/// A manual already on disk next to the ROM: `manuals/<stem>.pdf` or `<stem>.pdf`.
pub fn find_existing(rom: &Path) -> Option<PathBuf> {
    let dir = rom.parent()?;
    let stem = rom.file_stem()?.to_string_lossy().to_string();
    [dir.join(DIR).join(format!("{stem}.pdf")), dir.join(format!("{stem}.pdf"))].into_iter().find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;

    fn media(kind: &str, region: &str) -> Media {
        Media { kind: kind.into(), region: Some(region.into()), url: format!("https://x/{kind}-{region}"), format: Some("pdf".into()) }
    }

    #[test]
    fn every_system_has_an_id() {
        let unmapped: Vec<_> = crate::systems::SYSTEMS.iter().map(|s| s.folder).filter(|f| *f != "Android" && system_id(f).is_none()).collect();
        assert!(unmapped.is_empty(), "{unmapped:?}");
    }

    #[test]
    fn region_from_the_name_first() {
        let m = [media("box-2D", "us"), media("manuel", "jp"), media("manuel", "eu"), media("manuel", "us")];
        assert_eq!(pick_manual(&m, "Sonic (Europe).md").unwrap().url, "https://x/manuel-eu");
        assert_eq!(pick_manual(&m, "Sonic (Japan, Korea).md").unwrap().url, "https://x/manuel-jp");
        assert_eq!(pick_manual(&m, "Sonic.md").unwrap().url, "https://x/manuel-us");
        assert_eq!(pick_manual(&m[..2], "Sonic (USA).md").unwrap().url, "https://x/manuel-jp");
        assert!(pick_manual(&m[..1], "Sonic.md").is_none());
    }

    #[test]
    fn the_box_or_else_the_title_screen() {
        let m = [media("ss", "us"), media("sstitle", "wor"), media("box-2D", "jp"), media("box-2D", "eu")];
        let pick = |m: &[Media], f: &str| pick_cover(m, f).map(|m| m.url.clone());
        assert_eq!(pick(&m, "Sonic (Japan).md").unwrap(), "https://x/box-2D-jp");
        assert_eq!(pick(&m, "Sonic (USA).md").unwrap(), "https://x/box-2D-eu");
        assert_eq!(pick(&m[..2], "Homebrew.gb").unwrap(), "https://x/sstitle-wor");
        assert_eq!(pick(&[media("manuel", "us")], "Sonic.md"), None);
    }

    #[test]
    fn reads_an_answer() {
        // With the stray comma ScreenScraper sometimes leaves.
        let json = "{\"header\":{\"success\":\"true\"},\"response\":{\"jeu\":{\"id\":\"3\",\"medias\":[\
            {\"type\":\"manuel\",\"url\":\"https://x/m\",\"region\":\"us\",\"format\":\"pdf\"},\
            {\"type\":\"box-2D\",\"url\":\"https://a\",\"region\":\"us\",\"format\":\"png\"}],\n\t\t}}}";
        let (id, medias) = parse_game(json).unwrap();
        assert_eq!((id.as_str(), medias.len()), ("3", 2));
        assert_eq!(pick_manual(&medias, "Sonic.md").unwrap().url, "https://x/m");
    }

    #[test]
    fn status_codes() {
        assert_eq!(status_miss(404, ""), Miss::NoGame);
        assert!(matches!(status_miss(430, ""), Miss::Fatal(_)));
        assert!(matches!(status_miss(403, ""), Miss::Fatal(_)));
        assert!(matches!(status_miss(500, "oops"), Miss::Error(_)));
    }

    #[test]
    fn query_has_the_account_only_when_set() {
        let mut c = Creds { dev_id: " dev ".into(), dev_password: "p".into(), ..Default::default() };
        let l = Lookup { file_name: "A (USA).sfc", size: 10, crc: Some("ABCD0123".into()), system: Some(4) };
        let q = query(&c, &l);
        assert!(q.contains(&("devid", "dev".into())) && q.contains(&("systemeid", "4".into())) && q.contains(&("crc", "ABCD0123".into())));
        assert!(!q.iter().any(|(k, _)| *k == "ssid"));
        c.user = "me".into();
        assert!(query(&c, &l).contains(&("ssid", "me".into())));
    }

    #[test]
    fn creds_round_trip_and_crc() {
        let t = TempDir::new();
        assert!(!Creds::load(t.path()).ready());
        let c = Creds { dev_id: "d".into(), dev_password: "p".into(), user: "u".into(), password: "q".into() };
        c.save(t.path()).unwrap();
        assert_eq!(Creds::load(t.path()), c);
        let v = CredsView::from(&c);
        assert!(v.has_dev_password && v.has_password);
        let f = t.put("a.bin", "123456789");
        assert_eq!(crc32(&f).as_deref(), Some("CBF43926"));
    }

    #[test]
    fn saves_next_to_the_rom_or_in_the_data_folder() {
        let t = TempDir::new();
        let rom = t.put("roms/SNES/Game (USA).sfc", "x");
        let places = target(&rom, &t.path().join("data"), "SNES");
        let p = store(b"%PDF-1", &places).unwrap();
        assert_eq!(p, t.path().join("roms/SNES/manuals/Game (USA).pdf"));
        assert_eq!(find_existing(&rom), Some(p));
        // The ROM's folder cannot be used: "manuals" is a file there.
        let rom2 = t.put("ro/Other.sfc", "x");
        t.put("ro/manuals", "not a folder");
        let p2 = store(b"%PDF-1", &target(&rom2, &t.path().join("data"), "SNES")).unwrap();
        assert_eq!(p2, t.path().join("data/manuals/SNES/Other.pdf"));
    }

    /// A ScreenScraper of one game, on a local port: answers with the manual, or with `code`.
    fn server(code: u16) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use std::io::{BufRead, BufReader, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let (b, s) = (base.clone(), seen.clone());
        std::thread::spawn(move || {
            for stream in l.incoming().flatten() {
                let mut line = String::new();
                let mut r = BufReader::new(&stream);
                r.read_line(&mut line).unwrap();
                while { let mut h = String::new(); r.read_line(&mut h).unwrap() > 2 } {}
                let path = line.split(' ').nth(1).unwrap_or("").to_string();
                s.lock().unwrap().push(path.clone());
                let (status, body): (u16, Vec<u8>) = if path.starts_with("/jeuInfos.php") {
                    if code != 200 { (code, b"Erreur".to_vec()) } else {
                        (200, format!(r#"{{"response":{{"jeu":{{"id":"9","medias":[{{"type":"manuel","region":"eu","format":"pdf","url":"{b}/manual?devpassword=secret"}}]}}}}}}"#).into_bytes())
                    }
                } else {
                    (200, b"%PDF-1.4 manual".to_vec())
                };
                let mut w = &stream;
                let _ = write!(w, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = w.write_all(&body);
            }
        });
        (base, seen)
    }

    #[tokio::test]
    async fn downloads_from_screenscraper() {
        let creds = Creds { dev_id: "dev".into(), dev_password: "secret".into(), ..Default::default() };
        let l = Lookup { file_name: "Game (Europe).md", size: 5, crc: None, system: system_id("Genesis") };
        let (base, seen) = server(200);
        assert_eq!(fetch(&client(), &base, &creds, &l).await.unwrap(), b"%PDF-1.4 manual");
        let seen = seen.lock().unwrap().clone();
        assert!(seen[0].contains("romnom=Game+%28Europe%29.md") && seen[0].contains("systemeid=1"), "{seen:?}");
        assert!(seen[1].starts_with("/manual"));

        let (base, _) = server(404);
        assert_eq!(fetch(&client(), &base, &creds, &l).await.unwrap_err(), Miss::NoGame);
        let (base, _) = server(430);
        assert!(matches!(fetch(&client(), &base, &creds, &l).await.unwrap_err(), Miss::Fatal(_)));
        // A network error must not show the URL: it has the password in it.
        let Miss::Error(e) = fetch(&client(), "http://127.0.0.1:1", &creds, &l).await.unwrap_err() else { panic!() };
        assert!(!e.contains("secret"), "{e}");
    }
}
