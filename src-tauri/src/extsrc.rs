//! Extra metadata sources that need the user's own keys: ScreenScraper and IGDB.
//! They fill in what libretro does not have (descriptions, and data for systems
//! like Saturn and Dreamcast that libretro has no metadata for).

use crate::scrape::{norm, Meta};
use rusqlite::Connection;
use serde_json::Value;
use std::time::{Duration, Instant};

#[derive(Default, Clone)]
pub struct Keys {
    pub igdb_client_id: String,
    pub igdb_client_secret: String,
    pub ss_devid: String,
    pub ss_devpassword: String,
    pub ss_user: String,
    pub ss_password: String,
}

impl Keys {
    pub fn load(conn: &Connection) -> Keys {
        let g = |k: &str| crate::db::get_setting(conn, k).ok().flatten().unwrap_or_default().trim().to_string();
        Keys {
            igdb_client_id: g("igdb_client_id"),
            igdb_client_secret: g("igdb_client_secret"),
            ss_devid: g("ss_devid"),
            ss_devpassword: g("ss_devpassword"),
            ss_user: g("ss_user"),
            ss_password: g("ss_password"),
        }
    }
    pub fn has_any(&self) -> bool {
        self.has_igdb() || self.has_ss()
    }
    pub fn has_igdb(&self) -> bool {
        !self.igdb_client_id.is_empty() && !self.igdb_client_secret.is_empty()
    }
    /// ScreenScraper needs developer credentials; a user login on top raises the quota.
    pub fn has_ss(&self) -> bool {
        !self.ss_devid.is_empty() && !self.ss_devpassword.is_empty()
    }
}

pub struct Found {
    pub meta: Meta,
    pub cover_png: Option<Vec<u8>>,
}

/// ScreenScraper system ids, by our system key (TortOS folder name).
pub fn ss_system(system: &str) -> Option<u32> {
    Some(match system {
        "Genesis" => 1,
        "Master System" => 2,
        "NES" => 3,
        "SNES" => 4,
        "Game Boy" => 9,
        "Game Boy Color" => 10,
        "Game Boy Advance" => 12,
        "Nintendo 64" => 14,
        "32X" => 19,
        "Sega CD" => 20,
        "Game Gear" => 21,
        "Saturn" => 22,
        "Dreamcast" => 23,
        "Neo Geo Pocket" => 25,
        "TurboGrafx-16" => 31,
        "PlayStation" => 57,
        "Arcade" => 75,
        "Neo Geo Pocket Color" => 82,
        "Neo Geo" => 142,
        "Pico-8" => 234,
        _ => return None,
    })
}

/// IGDB platform ids, by our system key.
pub fn igdb_platform(system: &str) -> Option<&'static str> {
    Some(match system {
        "NES" => "18,99",
        "SNES" => "19,58",
        "Nintendo 64" => "4",
        "Game Boy" => "33",
        "Game Boy Color" => "22",
        "Game Boy Advance" => "24",
        "Genesis" => "29",
        "Master System" => "64",
        "Game Gear" => "35",
        "Sega CD" => "78",
        "32X" => "30",
        "Saturn" => "32",
        "Dreamcast" => "23",
        "PlayStation" => "7",
        "TurboGrafx-16" => "86",
        "Neo Geo Pocket" => "119",
        "Neo Geo Pocket Color" => "120",
        "Neo Geo" => "80,79",
        "Arcade" => "52",
        _ => return None,
    })
}

pub struct Ext {
    client: reqwest::Client,
    keys: Keys,
    igdb_token: Option<String>,
    last_igdb: Option<Instant>,
    /// Set when a source refuses the credentials, so we stop asking it.
    ss_off: bool,
    igdb_off: bool,
}

/// Prefer English text and the US/world release.
fn pick_lang(arr: &Value) -> Option<String> {
    let a = arr.as_array()?;
    for lang in ["en", "us", "wor", "fr"] {
        if let Some(t) = a.iter().find(|x| x["langue"].as_str() == Some(lang)).and_then(|x| x["text"].as_str()) {
            return Some(t.trim().to_string());
        }
    }
    a.first().and_then(|x| x["text"].as_str()).map(|s| s.trim().to_string())
}

fn region_rank(r: &str) -> usize {
    ["us", "wor", "eu", "ss", "jp"].iter().position(|x| *x == r).unwrap_or(9)
}

fn non_empty(s: Option<String>) -> Option<String> {
    s.filter(|v| !v.trim().is_empty())
}

/// Parse a ScreenScraper `jeuInfos` answer. Returns the metadata and the best box-art URL.
pub fn parse_ss(v: &Value) -> Option<(Meta, Option<String>)> {
    let j = &v["response"]["jeu"];
    if !j.is_object() {
        return None;
    }
    let mut m = Meta::default();
    m.description = non_empty(pick_lang(&j["synopsis"]));
    m.developer = non_empty(j["developpeur"]["text"].as_str().map(String::from));
    m.publisher = non_empty(j["editeur"]["text"].as_str().map(String::from));
    m.players = non_empty(j["joueurs"]["text"].as_str().map(String::from));
    if let Some(dates) = j["dates"].as_array() {
        let mut d: Vec<&Value> = dates.iter().collect();
        d.sort_by_key(|x| region_rank(x["region"].as_str().unwrap_or("")));
        m.year = d.iter().filter_map(|x| x["text"].as_str()).map(|t| t.chars().take(4).collect::<String>()).find(|y| y.len() == 4 && y.chars().all(|c| c.is_ascii_digit()));
    }
    if let Some(gs) = j["genres"].as_array() {
        let names: Vec<String> = gs.iter().filter_map(|g| pick_lang(&g["noms"])).collect();
        if !names.is_empty() {
            m.genre = Some(names.join(", "));
        }
    }
    let mut boxes: Vec<&Value> = j["medias"].as_array().map(|a| a.iter().filter(|x| x["type"].as_str() == Some("box-2D")).collect()).unwrap_or_default();
    boxes.sort_by_key(|x| region_rank(x["region"].as_str().unwrap_or("")));
    let url = boxes.first().and_then(|x| x["url"].as_str()).map(String::from);
    Some((m, url))
}

/// Pick the IGDB result whose name matches the title best, then turn it into metadata.
pub fn parse_igdb(v: &Value, title: &str) -> Option<(Meta, Option<String>)> {
    let arr = v.as_array()?;
    let want = norm(title);
    let g = arr
        .iter()
        .find(|g| g["name"].as_str().map(norm) == Some(want.clone()))
        .or_else(|| arr.iter().find(|g| g["alternative_names"].as_array().map_or(false, |a| a.iter().any(|n| n["name"].as_str().map(norm) == Some(want.clone())))))
        .or_else(|| arr.first())?;
    let mut m = Meta::default();
    m.description = non_empty(g["summary"].as_str().map(String::from));
    if let Some(gs) = g["genres"].as_array() {
        let names: Vec<&str> = gs.iter().filter_map(|x| x["name"].as_str()).collect();
        if !names.is_empty() {
            m.genre = Some(names.join(", "));
        }
    }
    if let Some(ts) = g["first_release_date"].as_i64() {
        m.year = Some((1970 + ts.div_euclid(31_556_952)).to_string());
    }
    if let Some(ic) = g["involved_companies"].as_array() {
        let pick = |role: &str| ic.iter().find(|c| c[role].as_bool() == Some(true)).and_then(|c| c["company"]["name"].as_str()).map(String::from);
        m.developer = pick("developer");
        m.publisher = pick("publisher");
    }
    let max = g["multiplayer_modes"].as_array().and_then(|a| a.iter().filter_map(|x| x["offlinemax"].as_i64()).max());
    m.players = match max {
        Some(n) if n > 1 => Some(format!("1-{n}")),
        _ => g["game_modes"].as_array().and_then(|a| {
            let names: Vec<&str> = a.iter().filter_map(|x| x["name"].as_str()).collect();
            (names == ["Single player"]).then(|| "1".to_string())
        }),
    };
    let cover = g["cover"]["image_id"].as_str().map(|id| format!("https://images.igdb.com/igdb/image/upload/t_cover_big_2x/{id}.jpg"));
    Some((m, cover))
}

fn merge(into: &mut Meta, from: Meta) {
    macro_rules! fill {
        ($($f:ident),*) => { $( if into.$f.is_none() { into.$f = from.$f; } )* };
    }
    fill!(genre, developer, publisher, year, players, description);
}

fn to_png(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.starts_with(b"\x89PNG") {
        return Ok(bytes.to_vec());
    }
    let img = image::load_from_memory(bytes).map_err(|e| format!("cover image: {e}"))?;
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

impl Ext {
    pub fn new(keys: Keys) -> Ext {
        let client = reqwest::Client::builder().timeout(Duration::from_secs(30)).user_agent("RetroLibrary/0.1").build().unwrap();
        Ext { client, keys, igdb_token: None, last_igdb: None, ss_off: false, igdb_off: false }
    }

    pub fn enabled(&self) -> bool {
        (self.keys.has_ss() && !self.ss_off) || (self.keys.has_igdb() && !self.igdb_off)
    }

    /// Look a game up in ScreenScraper (by file), then IGDB (by title), filling only what is missing.
    pub async fn lookup(&mut self, system: &str, title: &str, file_name: &str, size: i64, want_cover: bool, errors: &mut Vec<String>) -> Option<Found> {
        let mut meta = Meta::default();
        let mut cover_url: Option<String> = None;
        if self.keys.has_ss() && !self.ss_off {
            if let Some(sys) = ss_system(system) {
                match self.ss(sys, file_name, size).await {
                    Ok(Some((m, u))) => {
                        merge(&mut meta, m);
                        cover_url = u;
                    }
                    Ok(None) => {}
                    Err(e) => errors.push(e),
                }
            }
        }
        let complete = meta.description.is_some() && meta.genre.is_some() && (!want_cover || cover_url.is_some());
        if !complete && self.keys.has_igdb() && !self.igdb_off {
            if let Some(plat) = igdb_platform(system) {
                match self.igdb(plat, title).await {
                    Ok(Some((m, u))) => {
                        merge(&mut meta, m);
                        if cover_url.is_none() {
                            cover_url = u;
                        }
                    }
                    Ok(None) => {}
                    Err(e) => errors.push(e),
                }
            }
        }
        let mut cover_png = None;
        if want_cover {
            if let Some(u) = cover_url {
                match self.fetch(&u).await.and_then(|b| to_png(&b)) {
                    Ok(p) => cover_png = Some(p),
                    Err(e) => errors.push(format!("{title}: {e}")),
                }
            }
        }
        if meta.is_empty() && cover_png.is_none() {
            None
        } else {
            Some(Found { meta, cover_png })
        }
    }

    async fn fetch(&self, url: &str) -> Result<Vec<u8>, String> {
        let r = self.client.get(url).send().await.map_err(|e| e.to_string())?;
        if !r.status().is_success() {
            return Err(format!("{url}: HTTP {}", r.status().as_u16()));
        }
        Ok(r.bytes().await.map_err(|e| e.to_string())?.to_vec())
    }

    async fn ss(&mut self, system: u32, file_name: &str, size: i64) -> Result<Option<(Meta, Option<String>)>, String> {
        let k = &self.keys;
        let mut q: Vec<(&str, String)> = vec![
            ("devid", k.ss_devid.clone()),
            ("devpassword", k.ss_devpassword.clone()),
            ("softname", "RetroLibrary".into()),
            ("output", "json".into()),
            ("systemeid", system.to_string()),
            ("romtype", "rom".into()),
            ("romnom", file_name.to_string()),
        ];
        if size > 0 {
            q.push(("romtaille", size.to_string()));
        }
        if !k.ss_user.is_empty() {
            q.push(("ssid", k.ss_user.clone()));
            q.push(("sspassword", k.ss_password.clone()));
        }
        let r = self.client.get("https://api.screenscraper.fr/api2/jeuInfos.php").query(&q).send().await.map_err(|e| format!("ScreenScraper: {e}"))?;
        let code = r.status().as_u16();
        match code {
            200 => {}
            404 => return Ok(None),
            400 | 401 | 403 => {
                self.ss_off = true;
                return Err(format!("ScreenScraper refused the credentials (HTTP {code}). Check them in Setup."));
            }
            423 => {
                self.ss_off = true;
                return Err("ScreenScraper API is closed right now (server overloaded). Try later.".into());
            }
            426 => {
                self.ss_off = true;
                return Err("ScreenScraper rejected this app's developer credentials (HTTP 426).".into());
            }
            429 | 430 | 431 => {
                self.ss_off = true;
                return Err(format!("ScreenScraper quota reached (HTTP {code}). Try again tomorrow, or add your user login in Setup."));
            }
            c => return Err(format!("ScreenScraper: HTTP {c}")),
        }
        let text = r.text().await.map_err(|e| e.to_string())?;
        let v: Value = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(_) => return Ok(None), // plain-text "not found" answers
        };
        Ok(parse_ss(&v))
    }

    async fn igdb_token(&mut self) -> Result<String, String> {
        if let Some(t) = &self.igdb_token {
            return Ok(t.clone());
        }
        let k = &self.keys;
        let r = self
            .client
            .post("https://id.twitch.tv/oauth2/token")
            .query(&[("client_id", k.igdb_client_id.as_str()), ("client_secret", k.igdb_client_secret.as_str()), ("grant_type", "client_credentials")])
            .send()
            .await
            .map_err(|e| format!("Twitch login: {e}"))?;
        if !r.status().is_success() {
            self.igdb_off = true;
            return Err(format!("IGDB: Twitch refused the Client ID / Secret (HTTP {}). Check them in Setup.", r.status().as_u16()));
        }
        let v: Value = r.json().await.map_err(|e| e.to_string())?;
        let t = v["access_token"].as_str().ok_or("IGDB: no access token in the Twitch answer")?.to_string();
        self.igdb_token = Some(t.clone());
        Ok(t)
    }

    async fn igdb(&mut self, platforms: &str, title: &str) -> Result<Option<(Meta, Option<String>)>, String> {
        let token = self.igdb_token().await?;
        // IGDB allows 4 requests per second.
        if let Some(t) = self.last_igdb {
            let gap = Duration::from_millis(300);
            if t.elapsed() < gap {
                tokio::time::sleep(gap - t.elapsed()).await;
            }
        }
        self.last_igdb = Some(Instant::now());
        let q = title.replace(['"', '\\'], " ");
        let body = format!(
            "search \"{q}\"; fields name,alternative_names.name,summary,first_release_date,genres.name,\
             involved_companies.company.name,involved_companies.developer,involved_companies.publisher,\
             game_modes.name,multiplayer_modes.offlinemax,cover.image_id; where platforms = ({platforms}); limit 10;"
        );
        let r = self
            .client
            .post("https://api.igdb.com/v4/games")
            .header("Client-ID", &self.keys.igdb_client_id)
            .bearer_auth(&token)
            .header("Accept", "application/json")
            .body(body)
            .send()
            .await
            .map_err(|e| format!("IGDB: {e}"))?;
        match r.status().as_u16() {
            200 => {}
            401 | 403 => {
                self.igdb_off = true;
                return Err("IGDB refused the token. Check the Client ID / Secret in Setup.".into());
            }
            c => return Err(format!("IGDB: HTTP {c}")),
        }
        let v: Value = r.json().await.map_err(|e| format!("IGDB: {e}"))?;
        Ok(parse_igdb(&v, title))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenscraper_answer() {
        let v: Value = serde_json::from_str(
            r#"{"response":{"jeu":{
              "noms":[{"region":"ss","text":"Road Rash"}],
              "synopsis":[{"langue":"fr","text":"Course"},{"langue":"en","text":"Motorbike racing with fights."}],
              "editeur":{"id":"1","text":"Electronic Arts"},"developpeur":{"id":"2","text":"Monkey Do"},
              "joueurs":{"text":"1"},
              "dates":[{"region":"jp","text":"1997-01-01"},{"region":"us","text":"1996-05-31"}],
              "genres":[{"id":"1","noms":[{"langue":"de","text":"Rennen"},{"langue":"en","text":"Race"}]}],
              "medias":[{"type":"ss","region":"wor","url":"https://x/ss.png"},
                        {"type":"box-2D","region":"jp","url":"https://x/jp.png"},
                        {"type":"box-2D","region":"us","url":"https://x/us.png"}]}}}"#,
        )
        .unwrap();
        let (m, url) = parse_ss(&v).unwrap();
        assert_eq!(m.description.as_deref(), Some("Motorbike racing with fights."));
        assert_eq!(m.year.as_deref(), Some("1996"));
        assert_eq!(m.genre.as_deref(), Some("Race"));
        assert_eq!(m.developer.as_deref(), Some("Monkey Do"));
        assert_eq!(url.as_deref(), Some("https://x/us.png"));
        assert!(parse_ss(&serde_json::json!({"response":{}})).is_none());
    }

    #[test]
    fn igdb_answer() {
        let v: Value = serde_json::from_str(
            r#"[{"name":"Road Rash 3D","summary":"no"},
                {"name":"Road Rash","summary":"Fight while racing.","first_release_date":833500800,
                 "genres":[{"name":"Racing"},{"name":"Sport"}],
                 "involved_companies":[{"company":{"name":"EA"},"developer":false,"publisher":true},
                                       {"company":{"name":"Monkey Do"},"developer":true,"publisher":false}],
                 "multiplayer_modes":[{"offlinemax":2}],"cover":{"image_id":"co1abc"}}]"#,
        )
        .unwrap();
        let (m, url) = parse_igdb(&v, "Road Rash").unwrap();
        assert_eq!(m.description.as_deref(), Some("Fight while racing."));
        assert_eq!(m.year.as_deref(), Some("1996"));
        assert_eq!(m.genre.as_deref(), Some("Racing, Sport"));
        assert_eq!(m.developer.as_deref(), Some("Monkey Do"));
        assert_eq!(m.publisher.as_deref(), Some("EA"));
        assert_eq!(m.players.as_deref(), Some("1-2"));
        assert_eq!(url.as_deref(), Some("https://images.igdb.com/igdb/image/upload/t_cover_big_2x/co1abc.jpg"));
    }

    #[test]
    fn merges_only_missing() {
        let mut a = Meta { genre: Some("Racing".into()), ..Default::default() };
        merge(&mut a, Meta { genre: Some("Race".into()), year: Some("1996".into()), ..Default::default() });
        assert_eq!(a.genre.as_deref(), Some("Racing"));
        assert_eq!(a.year.as_deref(), Some("1996"));
    }
}
