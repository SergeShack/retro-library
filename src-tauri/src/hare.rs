//! Client for TortOS "Over The Hare" HTTP file server.
//! Auth: POST /api/auth with the 4-digit PIN -> cookie `hare=<token>`.
//! The server does not accept chunked bodies, so uploads always send Content-Length.

use futures_util::StreamExt;
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use reqwest::header::{CONTENT_LENGTH, COOKIE, SET_COOKIE};
use serde::Deserialize;
use std::path::Path;
use std::time::Duration;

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

    /// The error's flag: true when a server answered, false when nothing was reachable.
    async fn connect_at(base: String, pin: &str) -> Result<Session, (bool, String)> {
        // The console is on the LAN: never route through a system proxy.
        let client = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(5))
            .build()
            .map_err(|e| (true, e.to_string()))?;
        let resp = client
            .post(format!("{base}/api/auth"))
            .header(reqwest::header::CONTENT_TYPE, "text/plain")
            .body(pin.trim().to_string())
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .map_err(|e| (false, format!("Cannot reach the console at {base}: {e}. Is Over The Hare (TortOS) or the Retro Library Companion app (Android) open?")))?;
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

    fn url(&self, api: &str, path: &str) -> String {
        format!("{}/api/{api}?p={}", self.base, enc(path))
    }

    pub async fn list(&self, path: &str) -> Result<Vec<Entry>, String> {
        let resp = self
            .client
            .get(self.url("list", path))
            .header(COOKIE, &self.cookie)
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(status_err(&format!("Listing {path}"), resp.status()));
        }
        let l: Listing = resp.json().await.map_err(|e| e.to_string())?;
        Ok(l.entries)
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
            .map_err(|e| e.to_string())?;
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
            .map_err(|e| e.to_string())?;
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
            .map_err(|e| e.to_string())?;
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
            .map_err(|e| e.to_string())?;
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
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(status_err(&format!("Upload {remote}"), resp.status()));
        }
        Ok(())
    }

    /// Streams a local file with an explicit Content-Length, reporting progress.
    pub async fn put_file<F>(&self, remote: &str, local: &Path, mut progress: F) -> Result<(), String>
    where
        F: FnMut(u64, u64) + Send + 'static,
    {
        let file = tokio::fs::File::open(local).await.map_err(|e| format!("{}: {e}", local.display()))?;
        let total = file.metadata().await.map_err(|e| e.to_string())?.len();
        let mut sent = 0u64;
        let mut last_report = 0u64;
        progress(0, total);
        let stream = tokio_util::io::ReaderStream::with_capacity(file, 256 * 1024).map(move |chunk| {
            if let Ok(c) = &chunk {
                sent += c.len() as u64;
                if sent - last_report >= 512 * 1024 || sent == total {
                    last_report = sent;
                    progress(sent, total);
                }
            }
            chunk
        });
        // Large ROMs over Wi-Fi: allow ~1 MB/s worst case plus slack.
        let timeout = Duration::from_secs(60 + total / (1024 * 1024));
        let resp = self
            .client
            .put(self.url("file", remote))
            .header(COOKIE, &self.cookie)
            .header(CONTENT_LENGTH, total)
            .body(reqwest::Body::wrap_stream(stream))
            .timeout(timeout)
            .send()
            .await
            .map_err(|e| format!("Upload {remote}: {e}"))?;
        if !resp.status().is_success() {
            return Err(status_err(&format!("Upload {remote}"), resp.status()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
