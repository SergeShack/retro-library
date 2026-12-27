//! Walkthroughs: the game's page on StrategyWiki, and the user's own PDF or text files.
//!
//! Only the address of a StrategyWiki page is looked up; the page opens in the browser.

use crate::log;
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const WIKI: &str = "https://strategywiki.org";
/// Next to the ROM: `<folder>/walkthroughs/<file name>.pdf` or `.txt`. The scan skips this folder.
pub const DIR: &str = "walkthroughs";
/// Nothing else is attached: the file is opened with whatever the system has for it.
const EXTS: &[&str] = &["pdf", "txt"];
/// What stays readable in the address of a wiki page.
const IN_PAGE: &AsciiSet = &NON_ALPHANUMERIC.remove(b'_').remove(b'-').remove(b'.').remove(b':').remove(b'(').remove(b')');

#[derive(Serialize, Debug, PartialEq)]
pub struct Page {
    pub url: String,
    /// False when no page has this title: the address is then a search on the wiki.
    pub found: bool,
}

/// The same for "Legend of Zelda, The - A Link to the Past" and "The Legend of Zelda: A Link to the Past".
fn key(title: &str) -> String {
    let plain: String = title
        .to_lowercase()
        .replace('&', " and ")
        .chars()
        .filter(|c| !matches!(c, '\'' | '’'))
        .map(|c| match c {
            'é' | 'è' | 'ê' => 'e',
            'ō' | 'ö' => 'o',
            'ū' | 'ü' => 'u',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    plain.split_whitespace().filter(|w| *w != "the").collect()
}

/// Words only: a dash or a quote means something in a wiki search.
fn words(title: &str) -> String {
    let plain: String = title.chars().map(|c| if c.is_alphanumeric() || matches!(c, '\'' | '’' | '&') { c } else { ' ' }).collect();
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The game's main page among the found ones. A chapter ("Game/Walkthrough") stands for its game.
fn pick<'a>(title: &str, pages: &'a [String]) -> Option<&'a str> {
    let want = key(title);
    if want.is_empty() {
        return None;
    }
    let main = pages.iter().find(|p| key(p) == want).map(String::as_str);
    main.or_else(|| pages.iter().filter_map(|p| p.split_once('/')).map(|(game, _)| game).find(|g| key(g) == want))
}

#[derive(Deserialize)]
struct Answer {
    query: Query,
}
#[derive(Deserialize)]
struct Query {
    search: Vec<Hit>,
}
#[derive(Deserialize)]
struct Hit {
    title: String,
}

pub async fn find_page(c: &reqwest::Client, base: &str, title: &str) -> Result<Page, String> {
    let words = words(title);
    let net = |e: reqwest::Error| format!("StrategyWiki cannot be reached: {}", e.without_url());
    let r = c
        .get(format!("{base}/w/api.php"))
        .query(&[("action", "query"), ("list", "search"), ("srnamespace", "0"), ("srlimit", "50"), ("srprop", ""), ("format", "json"), ("srsearch", &words)])
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(net)?;
    let code = r.status().as_u16();
    // The wiki may keep programs out, but not a browser: then its own search has to do.
    let pages: Vec<String> = match serde_json::from_str::<Answer>(&r.text().await.map_err(net)?) {
        Ok(a) => a.query.search.into_iter().map(|h| h.title).collect(),
        Err(_) => {
            log!("walkthrough: StrategyWiki answered {code} without a list of pages");
            vec![]
        }
    };
    Ok(match pick(title, &pages) {
        Some(p) => Page { url: format!("{base}/wiki/{}", utf8_percent_encode(&p.replace(' ', "_"), IN_PAGE)), found: true },
        None => Page { url: format!("{base}/w/index.php?title=Special:Search&search={}", utf8_percent_encode(&words, NON_ALPHANUMERIC)), found: false },
    })
}

/// Copies the user's file next to the ROM, or into the data folder if that cannot be written.
/// Never writes over a file that is there already.
pub fn attach(src: &Path, rom: &Path, data_dir: &Path, system: &str) -> Result<PathBuf, String> {
    let ext = src.extension().map(|e| e.to_string_lossy().to_lowercase()).filter(|e| EXTS.contains(&e.as_str())).ok_or("Only PDF and TXT files can be attached.")?;
    let data = std::fs::read(src).map_err(|e| format!("Cannot read the file: {e}"))?;
    let stem = rom.file_stem().map_or("walkthrough".into(), |s| s.to_string_lossy().to_string());
    // The folder of a game on an unplugged drive is not made anew.
    let beside = rom.parent().filter(|d| d.is_dir()).map(|d| d.join(DIR));
    let ours = data_dir.join(DIR).join(if system.is_empty() { "unknown" } else { system });
    let mut last = String::new();
    for dir in beside.into_iter().chain([ours]) {
        match put(&dir, &stem, &ext, &data) {
            Ok(p) => return Ok(p),
            Err(e) => last = format!("{}: {e}", dir.display()),
        }
    }
    Err(format!("Cannot save the walkthrough: {last}"))
}

fn put(dir: &Path, stem: &str, ext: &str, data: &[u8]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    for n in 1.. {
        let p = dir.join(if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({n}).{ext}") });
        // The user may have picked the very file that is there.
        if p.metadata().is_ok_and(|m| m.len() == data.len() as u64) && std::fs::read(&p).is_ok_and(|d| d == data) {
            return Ok(p);
        }
        match std::fs::File::create_new(&p) {
            Ok(mut f) => {
                return f.write_all(data).map(|_| p.clone()).inspect_err(|_| {
                    let _ = std::fs::remove_file(&p);
                })
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

/// A walkthrough already in `walkthroughs/` next to the ROM. Not right beside the ROM: a .txt there is often a readme.
pub fn find_existing(rom: &Path) -> Option<PathBuf> {
    let dir = rom.parent()?.join(DIR);
    let stem = rom.file_stem()?.to_string_lossy().to_string();
    EXTS.iter().map(|e| dir.join(format!("{stem}.{e}"))).find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;

    fn found(title: &str, pages: &[&str]) -> Option<String> {
        pick(title, &pages.iter().map(|p| p.to_string()).collect::<Vec<_>>()).map(str::to_string)
    }

    #[test]
    fn the_page_of_the_game_itself() {
        // As StrategyWiki answers.
        assert_eq!(found("Mortal Kombat II", &["Mortal Kombat II/Moves", "Mortal Kombat II"]).unwrap(), "Mortal Kombat II");
        assert_eq!(found("Contra Hard Corps", &["Contra: Hard Corps", "Contra: Hard Corps/Table of Contents"]).unwrap(), "Contra: Hard Corps");
        assert_eq!(
            found("Legend of Zelda, The - A Link to the Past", &["Zelda", "The Legend of Zelda: A Link to the Past/The Lost Woods"]).unwrap(),
            "The Legend of Zelda: A Link to the Past"
        );
        assert_eq!(found("Super Mario World", &["Super Mario Advance 2: Super Mario World", "Super Mario World/Star World 2"]).unwrap(), "Super Mario World");
        assert_eq!(found("Pokemon Emerald", &["Pokémon Emerald"]).unwrap(), "Pokémon Emerald");
        assert_eq!(found("Yoshis Island", &["Yoshi's Island"]).unwrap(), "Yoshi's Island");
        // Another part of the series is not the game.
        assert_eq!(found("Mortal Kombat", &["Mortal Kombat II", "Mortal Kombat II/Moves"]), None);
        assert_eq!(found("???", &["!!!"]), None);
    }

    /// A wiki that always gives the same answer.
    fn wiki(code: u16, body: &'static str) -> (String, std::sync::Arc<std::sync::Mutex<String>>) {
        use std::io::{BufRead, BufReader};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let asked = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let a = asked.clone();
        std::thread::spawn(move || {
            let (stream, _) = l.accept().unwrap();
            let mut r = BufReader::new(&stream);
            r.read_line(&mut a.lock().unwrap()).unwrap();
            while { let mut h = String::new(); r.read_line(&mut h).unwrap() > 2 } {}
            let _ = write!(&stream, "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        });
        (base, asked)
    }

    #[tokio::test]
    async fn asks_the_wiki() {
        let c = crate::manuals::client();
        let hits = r#"{"batchcomplete":"","query":{"search":[{"ns":0,"title":"Yoshi's Island: DS & Co","pageid":1}]}}"#;
        let (base, asked) = wiki(200, hits);
        let p = find_page(&c, &base, "Yoshi's Island - DS & Co").await.unwrap();
        assert_eq!(p, Page { url: format!("{base}/wiki/Yoshi%27s_Island:_DS_%26_Co"), found: true });
        assert!(asked.lock().unwrap().contains("srsearch=Yoshi%27s+Island+DS+%26+Co"), "{asked:?}");

        let (base, _) = wiki(200, r#"{"batchcomplete":"","query":{"search":[]}}"#);
        let p = find_page(&c, &base, "Some -Homebrew").await.unwrap();
        assert_eq!(p, Page { url: format!("{base}/w/index.php?title=Special:Search&search=Some%20Homebrew"), found: false });

        // A page that checks for a browser, in place of the answer.
        let (base, _) = wiki(403, "<html>");
        assert_eq!(find_page(&c, &base, "Zelda").await.unwrap(), Page { url: format!("{base}/w/index.php?title=Special:Search&search=Zelda"), found: false });
        assert!(find_page(&c, "http://127.0.0.1:1", "Zelda").await.unwrap_err().contains("cannot be reached"));
    }

    #[test]
    fn own_files_are_copied_and_nothing_is_overwritten() {
        let t = TempDir::new();
        let (rom, data) = (t.put("roms/SNES/Game (USA).sfc", "x"), t.path().join("data"));
        let guide = t.put("in/guide.TXT", "go left");
        let p = attach(&guide, &rom, &data, "SNES").unwrap();
        assert_eq!(p, t.path().join("roms/SNES/walkthroughs/Game (USA).txt"));
        assert!(guide.exists());
        assert_eq!(find_existing(&rom), Some(p.clone()));
        assert_eq!(attach(&p, &rom, &data, "SNES").unwrap(), p, "the file that is there already");
        let other = t.put("in/other.txt", "go right");
        assert_eq!(attach(&other, &rom, &data, "SNES").unwrap(), t.path().join("roms/SNES/walkthroughs/Game (USA) (2).txt"));
        assert_eq!(t.read("roms/SNES/walkthroughs/Game (USA).txt"), b"go left");
        assert!(attach(&t.put("in/evil.exe", "MZ"), &rom, &data, "SNES").is_err());

        // The ROM's folder cannot be used: "walkthroughs" is a file there. Or it is gone.
        t.put("ro/walkthroughs", "not a folder");
        assert_eq!(attach(&guide, &t.put("ro/Other.sfc", "x"), &data, "SNES").unwrap(), data.join("walkthroughs/SNES/Other.txt"));
        assert_eq!(attach(&guide, &t.path().join("gone/Lost.sfc"), &data, "").unwrap(), data.join("walkthroughs/unknown/Lost.txt"));
        assert!(!t.path().join("gone").exists());
    }
}
