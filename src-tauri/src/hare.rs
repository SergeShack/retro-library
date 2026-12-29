//! Client for TortOS "Over The Hare" HTTP file server.
//! Auth: POST /api/auth with the 4-digit PIN -> cookie `hare=<token>`.
//! The server does not accept chunked bodies, so uploads always send Content-Length.

use crate::applog::log;
use crate::space::Volume;
use futures_util::StreamExt;
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use reqwest::header::{CONTENT_LENGTH, COOKIE, SET_COOKIE};
use serde::Deserialize;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// An upload may take as long as it needs, but not stand still for this long. The console itself
/// hangs up after 20 seconds of silence.
const STALL: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 60 });
/// For the answer after the last byte: the card may still be writing.
const FINISH: Duration = Duration::from_secs(if cfg!(test) { 5 } else { 180 });

const PATH_SET: &AsciiSet = &NON_ALPHANUMERIC.remove(b'/').remove(b'-').remove(b'_').remove(b'.').remove(b'~');

#[derive(Clone, Debug)]
pub struct Session {
    pub base: String,
    cookie: String,
    client: reqwest::Client,
}

#[derive(Debug, Deserialize, serde::Serialize, Clone)]
pub struct Entry {
    pub name: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub dir: bool,
    #[serde(default)]
    pub size: u64,
    /// Unix seconds; only the companion sends it.
    #[serde(default)]
    pub mtime: u64,
}

/// Every file of one system on the handheld.
#[derive(Debug, Deserialize)]
pub struct Tree {
    pub files: Vec<TreeFile>,
    pub unread: Vec<Unread>,
}

#[derive(Debug, Deserialize)]
pub struct TreeFile {
    /// "SNES/Game/Game.sfc"
    pub path: String,
    pub size: u64,
    pub mtime: u64,
    /// Left out for the first storage.
    #[serde(default)]
    pub volume: usize,
}

/// A folder that is there but did not open.
#[derive(Debug, Deserialize)]
pub struct Unread {
    pub path: String,
    pub why: String,
}

#[derive(Debug, Deserialize)]
struct Listing {
    #[serde(default)]
    entries: Vec<Entry>,
}

pub fn normalize_host(host: &str) -> String {
    let h = host.trim().trim_end_matches('/');
    if h.starts_with("http://") || h.starts_with("https://") {
        h.to_string()
    } else {
        format!("http://{h}")
    }
}

fn enc(p: &str) -> String {
    utf8_percent_encode(p, PATH_SET).to_string()
}

/// Whether the console still answers this session.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Health {
    Ok,
    Offline,
    /// It answers, but was started again since, with a new PIN.
    Denied,
}

/// The error with its causes: reqwest itself only says "error sending request".
fn why(e: &dyn std::error::Error) -> String {
    let mut parts: Vec<String> = vec![];
    let mut next = Some(e);
    while let Some(e) = next {
        let t = e.to_string();
        if !parts.last().is_some_and(|p| p.contains(&t)) {
            parts.push(t);
        }
        next = e.source();
    }
    parts.join(": ")
}

fn status_err(what: &str, code: reqwest::StatusCode) -> String {
    match code.as_u16() {
        401 | 403 => format!("{what}: access denied (PIN changed? reconnect)"),
        404 => format!("{what}: not found"),
        429 => format!("{what}: too many attempts, wait 30 seconds"),
        507 => format!("{what}: no space left on the console SD card"),
        _ => format!("{what}: server error {code}"),
    }
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct App {
    pub package: String,
    pub label: String,
    #[serde(default)]
    pub game: bool,
    #[serde(default)]
    pub version: String,
}

impl Session {
    /// Without a port in the address, also tries the ones the Android companion uses.
    pub async fn connect(host: &str, pin: &str) -> Result<Session, String> {
        let base = normalize_host(host);
        let bare = base.trim_start_matches("http://").trim_start_matches("https://");
        let mut bases = vec![base.clone()];
        if !bare.contains(':') {
            bases.extend([8080, 8081].map(|p| format!("{base}:{p}")));
        }
        let mut first = None;
        for b in bases {
            match Self::connect_at(b, pin).await {
                Ok(s) => return Ok(s),
                Err((true, e)) => return Err(e),
                Err((false, e)) => {
                    first.get_or_insert(e);
                }
            }
        }
        Err(first.unwrap_or_default())
    }

    /// By the cable or by Wi-Fi, whichever answers; the cable if both do. An empty address is left out.
    pub async fn connect_either(usb: &str, wifi: &str, pin: &str) -> Result<Session, String> {
        /// The cable gets this much longer to answer.
        const AHEAD: Duration = Duration::from_millis(1500);
        let (usb, wifi) = (usb.trim(), wifi.trim());
        if usb.is_empty() || wifi.is_empty() || usb == wifi {
            return Self::connect(if usb.is_empty() { wifi } else { usb }, pin).await;
        }
        let (by_usb, by_wifi) = (Self::connect(usb, pin), Self::connect(wifi, pin));
        tokio::pin!(by_usb, by_wifi);
        let (first, other) = tokio::select! {
            r = &mut by_usb => match r {
                Ok(s) => return Ok(s),
                Err(e) => (Err(e), by_wifi.await),
            },
            r = &mut by_wifi => match r {
                Ok(s) => return Ok(match tokio::time::timeout(AHEAD, by_usb).await { Ok(Ok(u)) => u, _ => s }),
                Err(e) => (by_usb.await, Err(e)),
            },
        };
        match (first, other) {
            (Ok(s), _) | (_, Ok(s)) => Ok(s),
            // A console that answered says more than one that did not.
            (Err(a), Err(b)) if a == b => Err(a),
            (Err(a), Err(b)) => Err(match (a.starts_with("Cannot reach"), b.starts_with("Cannot reach")) {
                (true, false) => b,
                (false, true) => a,
                _ => format!("{a}\n{b}"),
            }),
        }
    }

    /// The error's flag: true when a server answered, false when nothing was reachable.
    async fn connect_at(base: String, pin: &str) -> Result<Session, (bool, String)> {
        // The console is on the LAN: never route through a system proxy.
        let client = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(5))
            // Less than the console's 20 seconds, so that a request never goes out on a connection it just closed.
            .pool_idle_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| (true, e.to_string()))?;
        let resp = client
            .post(format!("{base}/api/auth"))
            .header(reqwest::header::CONTENT_TYPE, "text/plain")
            .body(pin.trim().to_string())
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .map_err(|e| (false, format!("Cannot reach the console at {base}: {}. Is Over The Hare (TortOS) or the Retro Library Companion app (Android) open?", why(&e))))?;
        if !resp.status().is_success() {
            return Err((true, match resp.status().as_u16() {
                401 | 403 => "Wrong PIN".to_string(),
                c => status_err("Login", reqwest::StatusCode::from_u16(c).unwrap()),
            }));
        }
        let cookie = resp
            .headers()
            .get_all(SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .map(|v| v.split(';').next().unwrap_or("").trim().to_string())
            .find(|c| c.starts_with("hare="))
            .ok_or((true, "The console did not return a session cookie".to_string()))?;
        Ok(Session { base, cookie, client })
    }

    /// The session itself, without the cookie's name.
    pub fn token(&self) -> &str {
        self.cookie.trim_start_matches("hare=")
    }

    fn url(&self, api: &str, path: &str) -> String {
        format!("{}/api/{api}?p={}", self.base, enc(path))
    }

    pub async fn check(&self) -> Health {
        let r = self.client.get(self.url("list", "roms")).header(COOKIE, &self.cookie).timeout(Duration::from_secs(6)).send().await;
        match r {
            Ok(r) if r.status() == reqwest::StatusCode::UNAUTHORIZED => Health::Denied,
            Ok(_) => Health::Ok,
            Err(e) => {
                log!("{} does not answer: {}", self.base, why(&e));
                Health::Offline
            }
        }
    }

    pub async fn list(&self, path: &str) -> Result<Vec<Entry>, String> {
        let resp = self
            .client
            .get(self.url("list", path))
            .header(COOKIE, &self.cookie)
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|e| why(&e))?;
        if !resp.status().is_success() {
            return Err(status_err(&format!("Listing {path}"), resp.status()));
        }
        let l: Listing = resp.json().await.map_err(|e| e.to_string())?;
        Ok(l.entries)
    }

    /// All files of a system at once. None if this console cannot do that: TortOS, and the companion before 0.5.11.
    pub async fn tree(&self, system: &str) -> Option<Tree> {
        let b = self.get_api("tree", &format!("roms/{system}")).await.ok()??;
        serde_json::from_slice(&b).ok()
    }

    /// How much room there is, the storage for new games first. None if the console does not tell: TortOS says
    /// only what is free, and that only over the USB cable, where it needs to know if an update fits.
    pub async fn space(&self) -> Option<Vec<Volume>> {
        #[derive(Deserialize)]
        struct Volumes {
            volumes: Vec<Volume>,
        }
        #[derive(Deserialize)]
        struct Room {
            room: i64,
        }
        if let Some(v) = self.ask::<Volumes>("space").await {
            return Some(v.volumes).filter(|v| !v.is_empty());
        }
        let free = u64::try_from(self.ask::<Room>("update").await?.room).ok()?;
        Some(vec![Volume { name: "Card".into(), free, total: 0 }])
    }

    /// A short question that not every console knows.
    async fn ask<T: serde::de::DeserializeOwned>(&self, api: &str) -> Option<T> {
        let r = self.client.get(self.url(api, "")).header(COOKIE, &self.cookie).timeout(Duration::from_secs(8)).send().await.ok()?;
        if !r.status().is_success() {
            return None;
        }
        r.json().await.ok()
    }

    /// Creates a folder; "already exists" errors are ignored.
    pub async fn mkdir(&self, path: &str) -> Result<(), String> {
        let _ = self
            .client
            .post(self.url("mkdir", path))
            .header(COOKIE, &self.cookie)
            .header(CONTENT_LENGTH, 0)
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .map_err(|e| why(&e))?;
        Ok(())
    }

    /// Deletes a file (or an empty folder). Ok(false) when it was not there.
    pub async fn delete(&self, path: &str) -> Result<bool, String> {
        let resp = self
            .client
            .post(self.url("delete", path))
            .header(COOKIE, &self.cookie)
            .header(CONTENT_LENGTH, 0)
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .map_err(|e| why(&e))?;
        match resp.status().as_u16() {
            200..=299 => Ok(true),
            404 => Ok(false),
            _ => Err(status_err(&format!("Delete {path}"), resp.status())),
        }
    }

    pub async fn download(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        self.get_api("file", path).await
    }

    /// GET /api/<api>?p=<path>; None on 404.
    pub async fn get_api(&self, api: &str, path: &str) -> Result<Option<Vec<u8>>, String> {
        let resp = self
            .client
            .get(self.url(api, path))
            .header(COOKIE, &self.cookie)
            .timeout(Duration::from_secs(120))
            .send()
            .await
            .map_err(|e| why(&e))?;
        if resp.status().as_u16() == 404 {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Err(status_err(&format!("Download {api} {path}"), resp.status()));
        }
        Ok(Some(resp.bytes().await.map_err(|e| e.to_string())?.to_vec()))
    }

    /// Installed Android apps, from the Retro Library companion. None on a TortOS console.
    /// Is this the Android companion? TortOS has no /api/info and answers with an error status.
    pub async fn is_companion(&self) -> Result<bool, String> {
        let resp = self
            .client
            .get(self.url("info", ""))
            .header(COOKIE, &self.cookie)
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .map_err(|e| why(&e))?;
        if !resp.status().is_success() {
            return Ok(false);
        }
        let body = resp.text().await.map_err(|e| e.to_string())?;
        Ok(serde_json::from_str::<serde_json::Value>(&body).map_or(false, |v| v["kind"] == "retrolibrary-companion"))
    }

    pub async fn apps(&self) -> Result<Option<Vec<App>>, String> {
        match self.get_api("apps", "").await? {
            None => Ok(None),
            Some(b) => serde_json::from_slice(&b).map(Some).map_err(|e| e.to_string()),
        }
    }

    /// Downloads a file, reporting every piece. The local file is only complete if this is Ok.
    pub async fn get_file(&self, remote: &str, local: &Path, stop: &AtomicBool, mut progress: impl FnMut(u64)) -> Result<(), String> {
        let (start, mut got) = (Instant::now(), 0u64);
        let r = self.get_stream(remote, local, stop, &mut got, &mut progress).await;
        let (mb, secs) = (got as f64 / 1048576.0, start.elapsed().as_secs_f64());
        match &r {
            Ok(()) => log!("received {remote}: {mb:.1} MB in {secs:.0} s, {:.1} MB/s", mb / secs.max(0.001)),
            Err(e) => log!("NOT received after {mb:.1} MB and {secs:.0} s: {e}"),
        }
        r
    }

    async fn get_stream(&self, remote: &str, local: &Path, stop: &AtomicBool, got: &mut u64, progress: &mut impl FnMut(u64)) -> Result<(), String> {
        use tokio::io::AsyncWriteExt;
        let silent = |got: u64| format!("Download {remote}: the console stopped answering after {} MB. Check its Wi-Fi and that it is awake.", got >> 20);
        let request = self.client.get(self.url("file", remote)).header(COOKIE, &self.cookie).send();
        let resp = tokio::time::timeout(STALL, request).await.map_err(|_| silent(0))?.map_err(|e| format!("Download {remote}: {}", why(&e)))?;
        if !resp.status().is_success() {
            return Err(status_err(&format!("Download {remote}"), resp.status()));
        }
        let total = resp.content_length();
        let here = |e: std::io::Error| format!("{}: {e}", local.display());
        let mut file = tokio::fs::File::create(local).await.map_err(here)?;
        let mut body = resp.bytes_stream();
        while let Some(chunk) = tokio::time::timeout(STALL, body.next()).await.map_err(|_| silent(*got))? {
            if stop.load(Ordering::Relaxed) {
                return Err("Stopped".into());
            }
            let chunk = chunk.map_err(|e| format!("Download {remote}: the connection broke after {} MB ({})", *got >> 20, why(&e)))?;
            file.write_all(&chunk).await.map_err(here)?;
            *got += chunk.len() as u64;
            progress(chunk.len() as u64);
        }
        file.flush().await.map_err(here)?;
        match total {
            Some(t) if t != *got => Err(format!("Download {remote}: only {got} of {t} bytes came")),
            _ => Ok(()),
        }
    }

    pub async fn put_bytes(&self, remote: &str, data: Vec<u8>) -> Result<(), String> {
        let resp = self
            .client
            .put(self.url("file", remote))
            .header(COOKIE, &self.cookie)
            .header(CONTENT_LENGTH, data.len())
            .body(data)
            .timeout(Duration::from_secs(60))
            .send()
            .await
            .map_err(|e| why(&e))?;
        if !resp.status().is_success() {
            return Err(status_err(&format!("Upload {remote}"), resp.status()));
        }
        Ok(())
    }

    /// Streams a local file with an explicit Content-Length, reporting progress.
    pub async fn put_file<F>(&self, remote: &str, local: &Path, progress: F) -> Result<(), String>
    where
        F: FnMut(u64, u64) + Send + 'static,
    {
        let (start, sent) = (Instant::now(), Arc::new(AtomicU64::new(0)));
        let r = self.put_stream(remote, local, progress, sent.clone()).await;
        let (sent, secs) = (sent.load(Ordering::Relaxed) as f64 / 1048576.0, start.elapsed().as_secs_f64());
        match &r {
            Ok(()) => log!("sent {remote}: {sent:.1} MB in {secs:.0} s, {:.1} MB/s", sent / secs.max(0.001)),
            Err(e) => log!("NOT sent after {sent:.1} MB and {secs:.0} s: {e}"),
        }
        r
    }

    async fn put_stream<F>(&self, remote: &str, local: &Path, mut progress: F, count: Arc<AtomicU64>) -> Result<(), String>
    where
        F: FnMut(u64, u64) + Send + 'static,
    {
        let file = tokio::fs::File::open(local).await.map_err(|e| format!("{}: {e}", local.display()))?;
        let total = file.metadata().await.map_err(|e| e.to_string())?.len();
        let mut last_report = 0u64;
        progress(0, total);
        let counted = count.clone();
        let stream = tokio_util::io::ReaderStream::with_capacity(file, 256 * 1024).map(move |chunk| {
            if let Ok(c) = &chunk {
                let sent = counted.fetch_add(c.len() as u64, Ordering::Relaxed) + c.len() as u64;
                if sent - last_report >= 512 * 1024 || sent == total {
                    last_report = sent;
                    progress(sent, total);
                }
            }
            chunk
        });
        let request = self
            .client
            .put(self.url("file", remote))
            .header(COOKIE, &self.cookie)
            .header(CONTENT_LENGTH, total)
            .body(reqwest::Body::wrap_stream(stream))
            .send();
        let at = || format!("after {} of {} MB", count.load(Ordering::Relaxed) >> 20, total >> 20);
        let resp = tokio::select! {
            r = request => r.map_err(|e| format!("Upload {remote}: the connection broke {}. Is there room on the card, and is the console awake? ({})", at(), why(&e)))?,
            _ = stalled(&count, total) => return Err(format!("Upload {remote}: the console stopped answering {}. Check its Wi-Fi and that it is awake.", at())),
        };
        if !resp.status().is_success() {
            let code = resp.status();
            let said = tokio::time::timeout(Duration::from_secs(5), resp.text()).await.ok().and_then(|t| t.ok()).unwrap_or_default();
            let said: String = said.trim().chars().take(200).collect();
            return Err(status_err(&format!("Upload {remote}"), code) + &if said.is_empty() { said } else { format!(" ({said})") });
        }
        Ok(())
    }
}

/// Returns once the count has not moved for too long.
async fn stalled(count: &AtomicU64, total: u64) {
    let (mut last, mut since) = (0, Instant::now());
    loop {
        tokio::time::sleep(STALL / 20).await;
        let now = count.load(Ordering::Relaxed);
        if now != last {
            (last, since) = (now, Instant::now());
        }
        if since.elapsed() > if now >= total { FINISH } else { STALL } {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A console that reads `take` bytes of the upload, then answers with `reply` or says nothing more.
    fn odd_console(take: usize, reply: Option<&'static str>) -> Session {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let (mut got, mut buf) = (0, vec![0; 64 * 1024]);
            while got < take {
                // Slowly, but never standing still.
                std::thread::sleep(Duration::from_millis(150));
                match s.read(&mut buf) {
                    Ok(n) if n > 0 => got += n,
                    _ => return,
                }
            }
            match reply {
                Some("") => {}
                Some(r) => { let _ = s.write_all(r.as_bytes()); }
                None => std::thread::sleep(Duration::from_secs(8)),
            }
        });
        Session { base, cookie: String::new(), client: reqwest::Client::builder().no_proxy().build().unwrap() }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn upload_troubles() {
        let t = crate::testing::TempDir::new();
        let (small, big) = (t.put("small.bin", vec![1; 900 * 1024]), t.put("big.bin", vec![1; 64 << 20]));
        let send = |s: Session, f: std::path::PathBuf| async move { s.put_file("roms/x.bin", &f, |_, _| {}).await };
        let ok = "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n";
        let (slow, silent, broken, full, refused) = tokio::join!(
            // 2 seconds and more, longer than STALL: slow is fine.
            send(odd_console(900 * 1024, Some(ok)), small.clone()),
            send(odd_console(1, None), big.clone()),
            send(odd_console(1, Some("")), big.clone()),
            send(odd_console(900 * 1024, Some("HTTP/1.1 507 X\r\nContent-Length: 4\r\n\r\nfull")), small.clone()),
            send(odd_console(900 * 1024, Some("HTTP/1.1 400 X\r\nContent-Length: 8\r\n\r\nbad name")), small.clone()),
        );
        assert_eq!(slow, Ok(()));
        let silent = silent.unwrap_err();
        assert!(silent.contains("stopped answering after") && silent.contains("of 64 MB"), "{silent}");
        assert!(broken.unwrap_err().contains("the connection broke after"));
        assert!(full.unwrap_err().contains("no space left"));
        assert!(refused.unwrap_err().contains("bad name"));
    }

    #[test]
    fn encoding() {
        assert_eq!(enc("roms/NES/Contra (USA).zip"), "roms/NES/Contra%20%28USA%29.zip");
        assert_eq!(enc("roms/Game Boy/Pokémon.gb"), "roms/Game%20Boy/Pok%C3%A9mon.gb");
        assert_eq!(normalize_host(" 192.168.1.5/ "), "http://192.168.1.5");
    }
}

/// Runs against tools/mock_hare.py: `HARE_URL=127.0.0.1:8099 cargo test -- --ignored`
#[cfg(test)]
mod live {
    use super::*;
    #[tokio::test]
    #[ignore]
    async fn upload_roundtrip() {
        let host = std::env::var("HARE_URL").expect("HARE_URL");
        assert!(Session::connect(&host, "0000").await.is_err());
        let s = Session::connect(&host, "1234").await.unwrap();
        s.mkdir("roms/SNES").await.unwrap();
        s.mkdir("roms/SNES").await.unwrap(); // exists: ignored
        let tmp = std::env::temp_dir().join("Chrono Trigger (USA).sfc");
        let data: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&tmp, &data).unwrap();
        let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let c2 = calls.clone();
        s.put_file("roms/SNES/Chrono Trigger (USA).sfc", &tmp, move |a, b| c2.lock().unwrap().push((a, b))).await.unwrap();
        let got = s.download("roms/SNES/Chrono Trigger (USA).sfc").await.unwrap().unwrap();
        assert_eq!(got, data);
        let calls = calls.lock().unwrap();
        assert_eq!(calls.last(), Some(&(3_000_000, 3_000_000)));
        assert!(calls.len() > 3);
        let names: Vec<String> = s.list("roms/SNES").await.unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, vec!["Chrono Trigger (USA).sfc"]);
        assert!(s.download("roms/SNES/none.sfc").await.unwrap().is_none());
    }
}
