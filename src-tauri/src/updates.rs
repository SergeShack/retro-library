//! New versions of the app, from its releases on GitHub. Every release has `latest.json`, which names the
//! newest version and the checksum of each file, and `latest.json.sig`, its signature. Nothing is
//! installed unless that signature fits `update-key.pub`, so a changed release is not enough to get in.

use futures_util::StreamExt;
use semver::Version;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

const RELEASES: &str = "https://github.com/SergeShack/retro-library/releases";
/// Points the app at other releases, to try an update. They need the same signature.
const RELEASES_VAR: &str = "RETROLIBRARY_UPDATE_URL";
/// Given to the new version when the old one starts it.
pub const UPDATED_ARG: &str = "--updated";
/// No file of a release is near this size.
const MAX: u64 = 200 << 20;

#[derive(Deserialize)]
struct Latest {
    version: Version,
    files: HashMap<String, Asset>,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
struct Asset {
    name: String,
    size: u64,
    sha256: String,
}

/// A version newer than this one.
#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    pub version: Version,
    asset: Asset,
}

/// What the page shows.
#[derive(Serialize)]
pub struct UpdateView {
    pub version: String,
    pub size: u64,
    /// The release with its notes, for the browser.
    pub page: String,
}

impl Update {
    pub fn view(&self) -> UpdateView {
        UpdateView { version: self.version.to_string(), size: self.asset.size, page: format!("{RELEASES}/tag/v{}", self.version) }
    }
}

pub struct Source {
    base: String,
    key: Vec<u8>,
    platform: &'static str,
    client: reqwest::Client,
}

impl Source {
    /// None on systems that have no release files.
    pub fn new() -> Result<Option<Self>, String> {
        let platform = match std::env::consts::OS {
            os @ ("windows" | "macos") => os,
            _ => return Ok(None),
        };
        let base = std::env::var(RELEASES_VAR).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| RELEASES.into());
        Self::at(base, public_key(include_str!("../update-key.pub"))?, platform).map(Some)
    }

    fn at(base: String, key: Vec<u8>, platform: &'static str) -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .user_agent("RetroLibrary")
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Source { base, key, platform, client })
    }

    /// The newest version when it is newer than `current`.
    pub async fn check(&self, current: &Version) -> Result<Option<Update>, String> {
        let Some(json) = self.small("latest.json").await? else { return Ok(None) };
        let sig = self.small("latest.json.sig").await?.ok_or("The release has no signature")?;
        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, &self.key)
            .verify(&json, &sig)
            .map_err(|_| "The signature of the new version is wrong. Nothing was installed.")?;
        let mut latest: Latest = serde_json::from_slice(&json).map_err(|e| format!("latest.json: {e}"))?;
        let asset = latest.files.remove(self.platform);
        Ok(asset.filter(|_| latest.version > *current).map(|asset| Update { version: latest.version, asset }))
    }

    /// None when the newest release has no such file: it is from before updates.
    async fn small(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        let r = self.client.get(format!("{}/latest/download/{name}", self.base)).send().await.map_err(offline)?;
        if r.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let r = r.error_for_status().map_err(offline)?;
        Ok(Some(r.bytes().await.map_err(offline)?.to_vec()))
    }

    /// Downloads the file of `update` into `dir` and checks it.
    async fn download(&self, update: &Update, dir: &Path, progress: impl Fn(u64, u64)) -> Result<PathBuf, String> {
        use tokio::io::AsyncWriteExt;
        let Asset { name, size, sha256 } = &update.asset;
        if name.contains(['/', '\\']) || *size > MAX {
            return Err("latest.json names a wrong file".into());
        }
        let r = self.client.get(format!("{}/download/v{}/{name}", self.base, update.version)).send().await.map_err(offline)?;
        let mut body = r.error_for_status().map_err(offline)?.bytes_stream();
        let path = dir.join(name);
        let mut file = tokio::fs::File::create(&path).await.map_err(|e| no_write(dir, e))?;
        let (mut hash, mut done) = (ring::digest::Context::new(&ring::digest::SHA256), 0);
        while let Some(part) = body.next().await {
            let part = part.map_err(offline)?;
            done += part.len() as u64;
            if done > *size {
                break;
            }
            hash.update(&part);
            file.write_all(&part).await.map_err(|e| no_write(dir, e))?;
            progress(done, *size);
        }
        file.sync_all().await.map_err(|e| no_write(dir, e))?;
        let got: String = hash.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect();
        if done != *size || !got.eq_ignore_ascii_case(sha256) {
            return Err("The download is damaged. Try again.".into());
        }
        Ok(path)
    }

    /// Puts the new version in the place of `app` (the exe, or the Mac's .app). The running one goes on
    /// until it is closed. On Windows the old exe stays beside it as *.old.exe.
    pub async fn install(&self, update: &Update, app: &Path, progress: impl Fn(u64, u64)) -> Result<(), String> {
        let folder = app.parent().ok_or("The app has no folder")?;
        // In the same folder, so that the last step is only a rename.
        let work = WorkDir::new(folder)?;
        let file = self.download(update, &work.0, progress).await?;
        let (app, dir) = (app.to_path_buf(), work.0.clone());
        let mac = self.platform == "macos";
        tauri::async_runtime::spawn_blocking(move || {
            if mac {
                let new = unpack_app(&file, &dir)?;
                // Out of sight at once, and deleted with the work folder.
                return swap(&app, &new, &dir.join("old.app"));
            }
            let new = dir.join("new.exe");
            std::fs::write(&new, unzip(&std::fs::read(&file).map_err(|e| e.to_string())?, "RetroLibrary.exe")?).map_err(|e| no_write(&dir, e))?;
            swap(&app, &new, &app.with_extension("old.exe"))
        })
        .await
        .map_err(|e| e.to_string())?
    }
}

fn offline(e: reqwest::Error) -> String {
    match e.status() {
        Some(s) => format!("GitHub answered {s}"),
        None => "Cannot reach GitHub. Check the internet connection.".into(),
    }
}

fn no_write(dir: &Path, e: std::io::Error) -> String {
    format!("Cannot write to {} ({e}). Download the new version from the release page instead.", dir.display())
}

/// The key in a PEM file as openssl writes it.
fn public_key(pem: &str) -> Result<Vec<u8>, String> {
    let body: String = pem.lines().filter(|l| !l.starts_with("-----")).collect();
    let mut bits = (0u32, 0);
    let mut der = Vec::new();
    for c in body.trim_end_matches('=').bytes() {
        let v = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/".iter().position(|&x| x == c);
        bits = (bits.0 << 6 | v.ok_or("update-key.pub is damaged")? as u32, bits.1 + 6);
        if bits.1 >= 8 {
            bits.1 -= 8;
            der.push((bits.0 >> bits.1) as u8);
        }
    }
    // 12 bytes that say "Ed25519", then the key.
    match der.strip_prefix(b"\x30\x2a\x30\x05\x06\x03\x2b\x65\x70\x03\x21\x00") {
        Some(key) if key.len() == 32 => Ok(key.to_vec()),
        _ => Err("update-key.pub is not an Ed25519 key".into()),
    }
}

/// A folder for the download, gone when this is dropped.
struct WorkDir(PathBuf);

impl WorkDir {
    fn new(folder: &Path) -> Result<Self, String> {
        let dir = folder.join(".retro-library-update");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).map_err(|e| no_write(folder, e))?;
        Ok(WorkDir(dir))
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `app` becomes `old` and `new` becomes `app`, or all stays as it was. Works while `app` runs.
fn swap(app: &Path, new: &Path, old: &Path) -> Result<(), String> {
    let failed = |e: std::io::Error| no_write(app.parent().unwrap_or(app), e);
    if old.is_file() {
        std::fs::remove_file(old).map_err(failed)?;
    }
    std::fs::rename(app, old).map_err(failed)?;
    std::fs::rename(new, app).map_err(|e| {
        let _ = std::fs::rename(old, app);
        failed(e)
    })
}

/// One file out of a .zip.
fn unzip(zip: &[u8], name: &str) -> Result<Vec<u8>, String> {
    let bad = || "The new version's .zip is damaged".to_string();
    let n16 = |at: usize| zip.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).ok_or_else(bad);
    let n32 = |at: usize| zip.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).ok_or_else(bad);
    let end = zip.windows(4).rposition(|w| w == b"PK\x05\x06").ok_or_else(bad)?;
    let (count, mut at) = (n16(end + 10)?, n32(end + 16)?);
    for _ in 0..count {
        let (method, packed, size, len) = (n16(at + 10)?, n32(at + 20)?, n32(at + 24)?, n16(at + 28)?);
        if zip.get(at + 46..at + 46 + len) == Some(name.as_bytes()) {
            let head = n32(at + 42)?;
            let from = head + 30 + n16(head + 26)? + n16(head + 28)?;
            let data = zip.get(from..from + packed).ok_or_else(bad)?;
            let mut out = Vec::new();
            match method {
                0 => out.extend_from_slice(data),
                8 => drop(flate2::read::DeflateDecoder::new(data).take(MAX).read_to_end(&mut out).map_err(|_| bad())?),
                _ => return Err(bad()),
            }
            return if out.len() == size { Ok(out) } else { Err(bad()) };
        }
        at += 46 + len + n16(at + 30)? + n16(at + 32)?;
    }
    Err(format!("There is no {name} in the new version's .zip"))
}

/// Unpacks the Mac's .tar.gz and gives the .app in it.
fn unpack_app(file: &Path, dir: &Path) -> Result<PathBuf, String> {
    let to = dir.join("unpacked");
    std::fs::create_dir(&to).map_err(|e| no_write(dir, e))?;
    // The system's own tar keeps the links and permissions that the app's signature covers.
    run(std::process::Command::new("tar").arg("-xzf").arg(file).arg("-C").arg(&to))?;
    let app = std::fs::read_dir(&to)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "app"))
        .ok_or("There is no app in the download")?;
    #[cfg(all(target_os = "macos", not(test)))]
    run(std::process::Command::new("/usr/bin/codesign").args(["--verify", "--deep", "--strict"]).arg(&app))?;
    Ok(app)
}

fn run(cmd: &mut std::process::Command) -> Result<(), String> {
    let out = cmd.output().map_err(|e| format!("{}: {e}", cmd.get_program().to_string_lossy()))?;
    out.status.success().then_some(()).ok_or_else(|| String::from_utf8_lossy(&out.stderr).trim().to_string())
}

/// The exe, or on a Mac the .app around it.
pub fn this_app() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if !cfg!(target_os = "macos") {
        return Ok(exe);
    }
    // macOS runs an app that was never moved out of Downloads from a read-only copy.
    if exe.components().any(|c| c.as_os_str() == "AppTranslocation") {
        return Err("Move Retro Library to the Applications folder first, then open it from there and update.".into());
    }
    exe.ancestors().find(|p| p.extension().is_some_and(|x| x == "app")).map(Path::to_path_buf).ok_or("This is not an installed app".into())
}

/// Starts the new version. It waits until this one has closed, see `instance::claim_after`.
pub fn start(app: &Path) -> Result<(), String> {
    let mut cmd = if cfg!(target_os = "macos") {
        let mut open = std::process::Command::new("/usr/bin/open");
        open.arg("-n").arg(app).arg("--args");
        open
    } else {
        std::process::Command::new(app)
    };
    cmd.arg(UPDATED_ARG).spawn().map(drop).map_err(|e| format!("The new version is installed but did not start: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use std::io::{BufRead, BufReader, Write};

    fn key() -> Ed25519KeyPair {
        Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap()
    }

    /// Serves a folder laid out like the releases page.
    fn site(dir: &Path) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let (base, dir) = (format!("http://{}", listener.local_addr().unwrap()), dir.to_path_buf());
        std::thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let mut lines = BufReader::new(s.try_clone().unwrap()).lines().map_while(Result::ok);
                let path = lines.next().unwrap_or_default().split(' ').nth(1).unwrap_or("/").to_string();
                lines.take_while(|l| !l.is_empty()).for_each(drop);
                let (code, body) = std::fs::read(dir.join(&path[1..])).map_or(("404 Not Found", Vec::new()), |b| ("200 OK", b));
                let _ = write!(s, "HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = s.write_all(&body);
            }
        });
        base
    }

    /// Publishes `body` as version 1.3.0 for `platform`.
    fn publish(site: &TempDir, platform: &str, name: &str, body: &[u8]) {
        let sha: String = ring::digest::digest(&ring::digest::SHA256, body).as_ref().iter().map(|b| format!("{b:02x}")).collect();
        let json = serde_json::json!({ "version": "1.3.0", "files": { platform: { "name": name, "size": body.len(), "sha256": sha } } }).to_string();
        site.put(&format!("download/v1.3.0/{name}"), body);
        site.put("latest/download/latest.json", &json);
        site.put("latest/download/latest.json.sig", key().sign(json.as_bytes()));
    }

    fn source(site_dir: &TempDir, platform: &'static str) -> Source {
        Source::at(site(site_dir.path()), key().public_key().as_ref().to_vec(), platform).unwrap()
    }

    /// A .zip with a stored and a deflated file.
    fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let (mut out, mut dir) = (Vec::new(), Vec::new());
        for (i, (name, data)) in files.iter().enumerate() {
            let method = if i % 2 == 0 { 8u16 } else { 0 };
            let mut packed = data.to_vec();
            if method == 8 {
                let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                e.write_all(data).unwrap();
                packed = e.finish().unwrap();
            }
            let at = out.len() as u32;
            let mut middle = Vec::new();
            for n in [20, 0, method, 0, 0] {
                middle.extend(n.to_le_bytes());
            }
            for n in [0, packed.len() as u32, data.len() as u32] {
                middle.extend(n.to_le_bytes());
            }
            middle.extend((name.len() as u16).to_le_bytes());
            middle.extend(0u16.to_le_bytes());
            out.extend(b"PK\x03\x04");
            out.extend(&middle);
            out.extend(name.as_bytes());
            out.extend(&packed);
            dir.extend(b"PK\x01\x02\x14\0");
            dir.extend(&middle);
            dir.extend([0; 10]);
            dir.extend(at.to_le_bytes());
            dir.extend(name.as_bytes());
        }
        let (at, count) = (out.len() as u32, files.len() as u16);
        out.extend(&dir);
        out.extend(b"PK\x05\x06\0\0\0\0");
        out.extend([count.to_le_bytes(), count.to_le_bytes()].concat());
        out.extend((dir.len() as u32).to_le_bytes());
        out.extend(at.to_le_bytes());
        out.extend([0, 0]);
        out
    }

    #[test]
    fn the_key_file_is_good() {
        assert_eq!(public_key(include_str!("../update-key.pub")).unwrap().len(), 32);
        assert!(public_key("-----BEGIN PUBLIC KEY-----\nAAAA\n-----END PUBLIC KEY-----").is_err());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn replaces_the_exe() {
        let (web, pc) = (TempDir::new(), TempDir::new());
        publish(&web, "windows", "RetroLibrary-win64.zip", &zip(&[("LICENSE", b"text"), ("more", b"x"), ("RetroLibrary.exe", b"new version")]));
        let exe = pc.put("RetroLibrary.exe", "old version");
        pc.put("RetroLibrary.old.exe", "older version");
        pc.put("RetroLibraryData/library.db", "games");
        let s = source(&web, "windows");
        assert_eq!(s.check(&Version::new(1, 3, 0)).await, Ok(None));
        assert_eq!(s.check(&Version::new(1, 10, 0)).await, Ok(None), "never back to an older one");
        let new = s.check(&Version::new(1, 2, 9)).await.unwrap().unwrap();
        s.install(&new, &exe, |_, _| ()).await.unwrap();
        assert_eq!(pc.files(), ["RetroLibrary.exe", "RetroLibrary.old.exe", "RetroLibraryData/library.db"]);
        assert_eq!((pc.read("RetroLibrary.exe"), pc.read("RetroLibrary.old.exe")), (b"new version".into(), b"old version".into()));
        assert!(!pc.path().join(".retro-library-update").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn replaces_the_mac_app() {
        let (web, mac, build) = (TempDir::new(), TempDir::new(), TempDir::new());
        build.put("Retro Library.app/Contents/MacOS/retro-library", "new");
        run(std::process::Command::new("tar").current_dir(build.path()).args(["-czf", "app.tar.gz", "Retro Library.app"])).unwrap();
        publish(&web, "macos", "app.tar.gz", &build.read("app.tar.gz"));
        mac.put("Games.app/Contents/MacOS/retro-library", "old");
        mac.put("Games.app/Contents/gone-in-the-new-one", "old");
        let s = source(&web, "macos");
        let new = s.check(&Version::new(1, 2, 0)).await.unwrap().unwrap();
        s.install(&new, &mac.path().join("Games.app"), |_, _| ()).await.unwrap();
        assert_eq!(mac.files(), ["Games.app/Contents/MacOS/retro-library"]);
        assert_eq!(mac.read("Games.app/Contents/MacOS/retro-library"), b"new");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn installs_nothing_that_is_not_signed() {
        let (web, pc) = (TempDir::new(), TempDir::new());
        let s = source(&web, "windows");
        let now = Version::new(1, 2, 0);
        assert_eq!(s.check(&now).await, Ok(None), "a release from before updates");

        let good = zip(&[("RetroLibrary.exe", b"new")]);
        publish(&web, "windows", "a.zip", &good);
        let new = s.check(&now).await.unwrap().unwrap();
        let exe = pc.put("RetroLibrary.exe", "old");
        for bad in [zip(&[("RetroLibrary.exe", b"bad")]), good[..good.len() - 1].to_vec(), [&good[..], b"x"].concat()] {
            web.put("download/v1.3.0/a.zip", bad);
            assert!(s.install(&new, &exe, |_, _| ()).await.unwrap_err().contains("damaged"));
        }
        assert_eq!((pc.files(), pc.read("RetroLibrary.exe")), (vec!["RetroLibrary.exe".to_string()], b"old".to_vec()));

        let json = String::from_utf8(web.read("latest/download/latest.json")).unwrap();
        web.put("latest/download/latest.json", json.replace("1.3.0", "1.4.0"));
        assert!(s.check(&now).await.unwrap_err().contains("signature"));
        std::fs::remove_file(web.path().join("latest/download/latest.json.sig")).unwrap();
        assert!(s.check(&now).await.is_err());
    }

    #[test]
    fn a_failed_swap_changes_nothing() {
        let t = TempDir::new();
        let app = t.put("a.exe", "old");
        assert!(swap(&app, &t.path().join("missing"), &t.path().join("a.old.exe")).is_err());
        assert_eq!((t.files(), t.read("a.exe")), (vec!["a.exe".to_string()], b"old".to_vec()));
    }

    /// Windows does not let anyone write to or delete a running exe, but renames it.
    #[test]
    fn swaps_a_running_program() {
        let t = TempDir::new();
        let exe = t.path().join(if cfg!(windows) { "app.exe" } else { "app" });
        std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        let mut running = std::process::Command::new(&exe).args(["--ignored", "--exact", "updates::tests::sleeper"]).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(500));
        let new = t.put("new", "new");
        let done = swap(&exe, &new, &t.path().join("app.old.exe"));
        let still = running.try_wait().unwrap().is_none();
        running.kill().unwrap();
        running.wait().unwrap();
        done.unwrap();
        assert!(still);
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
    }

    #[test]
    #[ignore = "started by swaps_a_running_program"]
    fn sleeper() {
        std::thread::sleep(Duration::from_secs(20));
    }
}
