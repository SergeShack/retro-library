//! The app's commands from end to end: files on disk, the database and a console over HTTP.

use super::*;
use tauri::Listener;
use crate::testing::{Console, Kind, TempDir, TestApp, ICON, PIN};

const GBA: &str = "Game Boy Advance";

async fn connect(t: &TestApp, c: &Console, name: &str) -> i64 {
    let known = db::list_devices(&t.state().db.lock().unwrap()).unwrap().into_iter().find(|d| d.name == name).map_or(0, |d| d.id);
    console_connect(t.state(), known, name.into(), c.host.clone(), String::new(), PIN.into()).await.unwrap().device.id
}

async fn scan(t: &TestApp, lib: &TempDir) -> scan::ScanResult {
    add_root(t.state(), lib.path().to_string_lossy().to_string()).unwrap();
    scan_library(t.handle(), t.state()).await.unwrap()
}

/// A library with one GBA game whose ROM says it saves to an EEPROM chip.
async fn gba_app() -> (TestApp, TempDir, i64) {
    let (t, lib) = (TestApp::new(), TempDir::new());
    lib.put("gba/Quest (USA).gba", b"....EEPROM_V124....");
    scan(&t, &lib).await;
    let id = t.game("Quest (USA).gba").id;
    (t, lib, id)
}

/// 128 KB as TortOS keeps it, with the progress in the first bytes.
fn tortos_save(progress: &[u8]) -> Vec<u8> {
    let mut v = vec![0xff; 0x20000];
    v[..progress.len()].copy_from_slice(progress);
    v
}

async fn transfer(t: &TestApp, backup: i64, states: bool) -> TransferView {
    let plan = plan_transfer(t.state(), backup, states).await.unwrap();
    let writes: Vec<String> = plan.plan.writes.iter().map(|w| w.shown.clone()).collect();
    assert_eq!(apply_transfer(t.state(), backup, states, writes.clone(), plan.plan.remove.clone()).await.unwrap(), writes.len());
    plan
}

#[tokio::test(flavor = "multi_thread")]
async fn sends_a_game_finds_it_and_deletes_it() {
    let (t, lib, c) = (TestApp::new(), TempDir::new(), Console::start(Kind::TortOs));
    // A two-disc game: playlist -> sheets in a subfolder -> tracks.
    lib.put("psx/Epic/Epic.m3u", "discs/Epic 1.cue\r\ndiscs/Epic 2.cue\r\n");
    for d in ["1", "2"] {
        lib.put(&format!("psx/Epic/discs/Epic {d}.cue"), format!("FILE \"Epic {d}.bin\" BINARY\n"));
        lib.put(&format!("psx/Epic/discs/Epic {d}.bin"), format!("disc {d}"));
    }
    lib.put("snes/Chrono (USA).sfc", "rom");
    let mut jpg = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(4, 4).write_to(&mut jpg, image::ImageFormat::Jpeg).unwrap();
    lib.put("snes/Imgs/Chrono (USA).jpg", jpg.into_inner());
    lib.put("DOS/doom.iso", "not a console game");
    let r = scan(&t, &lib).await;
    assert_eq!((r.covers, r.skipped_unknown), (1, 1), "{r:?}");
    let (chrono, epic) = (t.game("Chrono (USA).sfc"), t.game("Epic.m3u"));

    let dev = connect(&t, &c, "Brick").await;
    c.put("saves/Chrono (USA).srm", "progress");
    let sent = send_to_console(t.handle(), t.state(), vec![chrono.id, epic.id]).await.unwrap();
    assert!(sent.iter().all(|r| r.ok), "{:?}", sent.iter().map(|r| &r.error).collect::<Vec<_>>());
    assert_eq!(
        c.card.files(),
        ["roms/PlayStation/Epic/Epic.m3u", "roms/PlayStation/Epic/discs/Epic 1.bin", "roms/PlayStation/Epic/discs/Epic 1.cue",
         "roms/PlayStation/Epic/discs/Epic 2.bin", "roms/PlayStation/Epic/discs/Epic 2.cue", "roms/SNES/.media/Chrono (USA).png", "roms/SNES/Chrono (USA).sfc", "saves/Chrono (USA).srm"]
    );
    assert!(c.card.read("roms/SNES/.media/Chrono (USA).png").starts_with(b"\x89PNG"), "the JPEG cover is converted");
    // The playlist goes last, so the console never lists a half-copied game.
    let puts: Vec<String> = c.log.lock().unwrap().iter().filter(|l| l.starts_with("PUT")).cloned().collect();
    assert_eq!(puts.last().unwrap(), "PUT file roms/PlayStation/Epic/Epic.m3u");
    assert_eq!(t.game("Epic.m3u").devices, [dev]);
    assert!(t.game("Epic.m3u").last_sent_at.is_some());

    // Deleted on the console itself: a refresh notices.
    std::fs::remove_file(c.card.path().join("roms/SNES/Chrono (USA).sfc")).unwrap();
    assert_eq!(console_refresh(t.handle(), t.state()).await.unwrap().found, 1);
    assert!(t.game("Chrono (USA).sfc").devices.is_empty());
    send_to_console(t.handle(), t.state(), vec![chrono.id]).await.unwrap();

    let r = remove_from_console(t.state(), vec![chrono.id, epic.id]).await.unwrap();
    assert_eq!((r.removed, r.files, r.errors.len()), (2, 6, 0));
    assert_eq!(c.card.files(), ["saves/Chrono (USA).srm"], "saves stay on the console");
    assert!(!c.card.path().join("roms/PlayStation/Epic").exists());
    assert!(t.game("Epic.m3u").devices.is_empty());
    assert!(lib.path().join("psx/Epic/Epic.m3u").exists(), "the PC keeps its files");
}

#[tokio::test(flavor = "multi_thread")]
async fn scummvm_games_are_folders() {
    for kind in [Kind::TortOs, Kind::Companion] {
        let (t, lib, c) = (TestApp::new(), TempDir::new(), Console::start(kind));
        for (f, data) in [("TENTACLE.000", "index".repeat(50)), ("MONSTER.SOU", "voices".repeat(90)), ("MANIAC/EN/00.LFL", "inside".into()), ("TENTACLE.PIF", "x".into())] {
            lib.put(&format!("ScummVM/DOTT/{f}"), data);
        }
        lib.put("ScummVM/Game v1.2/GAME.DAT", "x");
        lib.put("ScummVM/Remastered/setup_dott.exe", "installer");
        lib.put("ScummVM/DOTT.iso", "disc");
        let r = scan(&t, &lib).await;
        assert_eq!((r.found, r.skipped_unknown), (2, 0), "{r:?}");
        let dott = t.game("DOTT");
        assert_eq!((dott.system.as_deref(), dott.size, dott.discs), (Some("ScummVM"), 250 + 540 + 6 + 1, 0));
        assert_eq!(t.game("Game v1.2").title, "Game v1.2");
        // A second scan finds the same ones.
        let r = scan(&t, &lib).await;
        assert_eq!((r.found, r.added, r.removed, r.missing), (2, 0, 0, 0), "{r:?}");

        let dev = connect(&t, &c, "Duo").await;
        let sent = send_to_console(t.handle(), t.state(), vec![dott.id]).await.unwrap();
        assert!(sent[0].ok && sent[0].note.as_ref().unwrap().contains("Add Game"), "{:?}", sent[0].error);
        let there = ["MANIAC/EN/00.LFL", "MONSTER.SOU", "TENTACLE.000", "TENTACLE.PIF"].map(|f| format!("roms/ScummVM/DOTT/{f}"));
        assert_eq!(c.card.files(), there);

        // Without an extra it still counts as being there, without its data it does not.
        std::fs::remove_file(c.card.path().join(&there[3])).unwrap();
        c.put("roms/ScummVM/indy4cd/ATLANTIS/ATLANTIS.000", "atlantis");
        let r = console_refresh(t.handle(), t.state()).await.unwrap();
        assert_eq!((r.found, r.incomplete.len(), &r.unknown[..]), (1, 0, &["ScummVM/indy4cd".to_string()][..]));
        assert_eq!(t.game("DOTT").devices, [dev]);
        std::fs::remove_file(c.card.path().join(&there[1])).unwrap();
        let r = console_refresh(t.handle(), t.state()).await.unwrap();
        assert_eq!((r.found, &r.incomplete[..]), (0, &["DOTT".to_string()][..]));

        // The one that is only there comes over as a folder.
        let only_there = console_only(t.handle(), t.state()).await.unwrap();
        assert_eq!(only(&only_there), [("ScummVM", "indy4cd")]);
        let d = download_from_console(t.handle(), t.state(), vec!["ScummVM/indy4cd".into()], lib.path().to_string_lossy().to_string()).await.unwrap();
        assert_eq!((d.downloaded, d.ids.len(), d.errors.len()), (1, 1, 0), "{d:?}");
        assert_eq!(lib.read("ScummVM/indy4cd/ATLANTIS/ATLANTIS.000"), b"atlantis");

        // What the PC does not have stays on the console: it can be a save.
        assert!(send_to_console(t.handle(), t.state(), vec![dott.id]).await.unwrap()[0].ok);
        c.put("roms/ScummVM/DOTT/tentacle.s01", "save");
        let r = remove_from_console(t.state(), vec![dott.id, t.game("indy4cd").id]).await.unwrap();
        assert_eq!((r.removed, r.errors.len()), (2, 1), "{:?}", r.errors);
        assert_eq!(c.card.files(), ["roms/ScummVM/DOTT/tentacle.s01"]);
        assert!(!c.card.path().join("roms/ScummVM/indy4cd").exists() && !c.card.path().join("roms/ScummVM/DOTT/MANIAC").exists());
        assert_eq!(lib.files().len(), 8, "the PC keeps its files");

        // A game on a shelf is found, and sent back to its place.
        c.put("roms/ScummVM/Shelf/Game v1.2/GAME.DAT", "x");
        console_refresh(t.handle(), t.state()).await.unwrap();
        let g = t.game("Game v1.2");
        assert_eq!(g.devices, [dev]);
        assert!(send_to_console(t.handle(), t.state(), vec![g.id]).await.unwrap()[0].ok);
        assert_eq!(c.card.files(), ["roms/ScummVM/DOTT/tentacle.s01", "roms/ScummVM/Shelf/Game v1.2/GAME.DAT"]);
        let r = backup_saves(t.handle(), t.state(), vec![g.id]).await.unwrap();
        assert_eq!((r.saved, r.notes.len()), (0, 1));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn scummvm_saves_go_to_the_pc_and_back() {
    let (t, lib, c) = (TestApp::new(), TempDir::new(), Console::start(Kind::Companion));
    lib.put("ScummVM/DOTT/TENTACLE.000", "x");
    lib.put("ScummVM/Loom/000.LFL", "x");
    scan(&t, &lib).await;
    let (dott, loom) = (t.game("DOTT").id, t.game("Loom").id);
    connect(&t, &c, "Duo").await;
    let r = backup_saves(t.handle(), t.state(), vec![dott]).await.unwrap();
    assert_eq!((r.saved, &r.notes[..]), (0, &["Choose a Save Path in ScummVM".to_string()][..]));

    for (f, data) in [("tentacle.s00", "auto"), ("tentacle.s01", "one"), ("loom.s01", "loom"), ("sky-vm.001", "nobody's")] {
        c.put(&format!("saves/ScummVM/{f}"), data);
    }
    let r = backup_saves(t.handle(), t.state(), vec![dott]).await.unwrap();
    assert_eq!((r.saved, r.files, r.notes.len(), r.other_files), (1, 2, 0, 0));
    let r = backup_saves(t.handle(), t.state(), vec![]).await.unwrap();
    assert_eq!((r.saved, r.unchanged, r.other_files), (1, 1, 1), "saves of games the library does not have are kept too");
    assert_eq!(list_save_backups(t.state(), loom).unwrap().len(), 1);

    // Later the game went on. Putting the backup back leaves the new slot alone, and first keeps what is there.
    c.put("saves/ScummVM/tentacle.s01", "further");
    c.put("saves/ScummVM/tentacle.s02", "two");
    let backup = list_save_backups(t.state(), dott).unwrap()[0].id;
    let plan = transfer(&t, backup, false).await;
    assert_eq!(plan.plan.writes[1].shown, "/sd/Games/ScummVMsaves/tentacle.s01");
    assert!(plan.plan.remove.is_empty() && plan.plan.writes.iter().all(|w| w.replaces));
    assert_eq!((c.card.read("saves/ScummVM/tentacle.s01"), c.card.read("saves/ScummVM/tentacle.s02")), (b"one".to_vec(), b"two".to_vec()));
    let backups = list_save_backups(t.state(), dott).unwrap();
    assert_eq!((backups.len(), backups[0].files.len(), backups[0].note.as_str()), (2, 3, "before restore"));
    assert_eq!(c.card.read("saves/ScummVM/loom.s01"), b"loom");
}

#[tokio::test(flavor = "multi_thread")]
async fn sends_every_track_of_unusual_sheets() {
    let (t, lib, c) = (TestApp::new(), TempDir::new(), Console::start(Kind::TortOs));
    // Not UTF-8 (a Latin-1 comment), and a GDI with quoted names that have spaces.
    lib.put("psx/Cafe.cue", b"REM Caf\xe9\r\n\xe9\xe9\xe9\r\nFILE \"Cafe (Track 1).bin\" BINARY\r\n");
    lib.put("psx/Cafe (Track 1).bin", "t1");
    lib.put("dreamcast/Taxi.gdi", "2\n1 0 4 2352 \"Taxi (Track 1).bin\" 0\n2 600 0 2352 track02.raw 0\n");
    lib.put("dreamcast/Taxi (Track 1).bin", "t1");
    lib.put("dreamcast/track02.raw", "t2");
    let r = scan(&t, &lib).await;
    assert_eq!(r.found, 2, "{r:?}");
    connect(&t, &c, "Brick").await;
    let ids = vec![t.game("Cafe.cue").id, t.game("Taxi.gdi").id];
    assert!(send_to_console(t.handle(), t.state(), ids).await.unwrap().iter().all(|r| r.ok));
    assert_eq!(
        c.card.files(),
        ["roms/Dreamcast/Taxi/Taxi (Track 1).bin", "roms/Dreamcast/Taxi/Taxi.gdi", "roms/Dreamcast/Taxi/track02.raw", "roms/PlayStation/Cafe/Cafe (Track 1).bin", "roms/PlayStation/Cafe/Cafe.cue"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sends_disc_images_that_come_in_several_files() {
    let (t, lib, c) = (TestApp::new(), TempDir::new(), Console::start(Kind::TortOs));
    for f in ["Cyberia (EU).ccd", "Cyberia (EU).img", "Cyberia (EU).sub", "Bug.mds", "Bug.MDF", "NoSub.ccd", "NoSub.img", "Half.ccd", "Half.sub", "Tracks.cue"] {
        lib.put(&format!("Saturn/{f}"), f);
    }
    lib.put("Saturn/Tracks.cue", "FILE \"Tracks 1.bin\" BINARY\n");
    lib.put("Saturn/Set/Set.m3u", "Set 1.ccd\n");
    lib.put("Saturn/Set/Set 1.ccd", "sheet");
    lib.put("Saturn/Set/Set 1.img", "disc");
    let r = scan(&t, &lib).await;
    assert_eq!(r.found, 6, "{r:?}");
    connect(&t, &c, "Brick").await;

    let good: Vec<i64> = ["Cyberia (EU).ccd", "Bug.mds", "NoSub.ccd", "Set.m3u"].iter().map(|f| t.game(f).id).collect();
    let sent = send_to_console(t.handle(), t.state(), good.clone()).await.unwrap();
    assert!(sent.iter().all(|r| r.ok), "{:?}", sent.iter().map(|r| &r.error).collect::<Vec<_>>());
    assert_eq!(
        c.card.files(),
        ["Bug.MDF", "Bug.mds", "Cyberia (EU)/Cyberia (EU).ccd", "Cyberia (EU)/Cyberia (EU).img", "Cyberia (EU)/Cyberia (EU).sub", "NoSub/NoSub.ccd", "NoSub/NoSub.img",
            "Set/Set 1.ccd", "Set/Set 1.img", "Set/Set.m3u"]
            .map(|f| format!("roms/Saturn/{f}"))
    );
    let puts: Vec<String> = c.log.lock().unwrap().iter().filter(|l| l.starts_with("PUT") && l.contains("Cyberia")).cloned().collect();
    assert!(puts.last().unwrap().ends_with(".ccd"), "the sheet goes last: {puts:?}");
    let on = console_refresh(t.handle(), t.state()).await.unwrap();
    assert_eq!((on.found, on.incomplete.len(), on.unknown), (4, 0, vec![]));

    // Without the disc itself nothing is sent, and the game is not marked as sent.
    let before = c.card.files();
    for (game, missing) in [("Half.ccd", "Half.img"), ("Tracks.cue", "Tracks 1.bin")] {
        let r = send_to_console(t.handle(), t.state(), vec![t.game(game).id]).await.unwrap();
        assert!(!r[0].ok && r[0].error.as_ref().unwrap().ends_with(missing), "{:?}", r[0].error);
        assert!(t.game(game).devices.is_empty());
    }
    assert_eq!(c.card.files(), before);

    let r = remove_from_console(t.state(), good).await.unwrap();
    assert_eq!((r.removed, r.files, r.errors.len()), (4, 10, 0));
    assert!(c.card.files().is_empty());
}

/// Hears an event with progress: what it has as done and as total, each time.
fn hear(t: &TestApp, event: &str, done: &'static str) -> std::sync::Arc<Mutex<Vec<(u64, u64)>>> {
    let all = std::sync::Arc::new(Mutex::new(Vec::new()));
    let heard = all.clone();
    t.handle().listen_any(event, move |e| {
        let v: serde_json::Value = serde_json::from_str(e.payload()).unwrap();
        heard.lock().unwrap().push((v[done].as_u64().unwrap(), v["total"].as_u64().unwrap()));
    });
    all
}

/// One total for everything, up to which it only grows.
fn assert_grows(seen: &[(u64, u64)], total: u64) {
    assert!(seen.iter().all(|s| s.1 == total) && seen.windows(2).all(|w| w[0].0 <= w[1].0), "{seen:?}");
    assert_eq!(seen.last(), Some(&(total, total)), "{seen:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn progress_is_of_all_files_together() {
    let (t, lib, c) = (TestApp::new(), TempDir::new(), Console::start(Kind::TortOs));
    let sheet = "FILE \"Epic 1.bin\" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\nFILE \"Epic 2.bin\" BINARY\n  TRACK 02 AUDIO\n    INDEX 01 00:00:00\n";
    lib.put("roms/psx/Epic.cue", sheet);
    lib.put("roms/psx/Epic 1.bin", vec![1; 2352 * 600]);
    lib.put("roms/psx/Epic 2.bin", vec![2; 2352 * 300]);
    lib.put("roms/snes/Chrono.sfc", vec![3; 700_000]);
    lib.put("roms/snes/Gone.sfc", "gone");
    lib.put("roms/snes/Mario.sfc", vec![4; 5]);
    scan(&t, &lib).await;
    connect(&t, &c, "Brick").await;
    std::fs::remove_file(lib.path().join("roms/snes/Gone.sfc")).unwrap();

    let sent = hear(&t, "upload-progress", "sent");
    let ids = ["Epic.cue", "Gone.sfc", "Chrono.sfc", "Mario.sfc"].map(|n| t.game(n).id).to_vec();
    let r = send_to_console(t.handle(), t.state(), ids).await.unwrap();
    assert_eq!(r.iter().map(|r| r.ok).collect::<Vec<_>>(), [true, false, true, true]);
    let tracks = 2352 * 900;
    assert_grows(&sent.lock().unwrap(), tracks + sheet.len() as u64 + 700_005);

    // Joining and the comparing after it are one as well.
    let joined = hear(&t, "join-progress", "done");
    let disc = JoinDisc { id: t.game("Epic.cue").id, path: lib.path().join("roms/psx/Epic.cue").to_string_lossy().to_string() };
    join_tracks(t.handle(), t.state(), vec![disc], OldTracks::Delete).await.unwrap();
    assert_grows(&joined.lock().unwrap(), 2 * tracks);
}

#[tokio::test(flavor = "multi_thread")]
async fn connection_and_sending_errors() {
    let (t, lib, id) = gba_app().await;
    let c = Console::start(Kind::TortOs);
    assert_eq!(send_to_console(t.handle(), t.state(), vec![id]).await.err().unwrap(), "Console is not connected");
    let wrong = console_connect(t.state(), 0, "X".into(), c.host.clone(), String::new(), "0000".into()).await;
    assert_eq!(wrong.err().unwrap(), "Wrong PIN");
    assert!(list_devices(t.state()).unwrap().is_empty(), "a failed login adds no console");

    connect(&t, &c, "Brick").await;
    std::fs::remove_file(lib.path().join("gba/Quest (USA).gba")).unwrap();
    let r = send_to_console(t.handle(), t.state(), vec![id]).await.unwrap();
    assert!(!r[0].ok && r[0].error.as_ref().unwrap().starts_with("File not found"));
    assert_eq!(c.changes(), 0);
    assert!(t.game("Quest (USA).gba").devices.is_empty());
    assert_eq!(import_stats(t.state()).await.err().unwrap(), "No play stats on this console (only TortOS keeps them)");
    console_disconnect(t.state()).await.unwrap();
    assert!(console_refresh(t.handle(), t.state()).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn backs_up_saves_from_tortos() {
    let (t, lib) = (TestApp::new(), TempDir::new());
    lib.put("snes/Chrono.sfc", "rom");
    lib.put("gb/Tetris.gb", "rom");
    scan(&t, &lib).await;
    let c = Console::start(Kind::TortOs);
    connect(&t, &c, "Brick").await;
    c.put("saves/Chrono.srm", "flat"); // older TortOS
    c.put("saves/Game Boy/Tetris.srm", "by system"); // newer TortOS
    c.put("states/SNES/Chrono.sfc.1.state", "state");
    c.put("states/SNES/Chrono.sfc.1.bmp", "shot");
    c.put("states/SNES/other core/Chrono.sfc.auto.state", "auto");
    c.put("saves/Chrono 2.srm", "a game that is not in the library");
    let before = c.card.files();

    let r = backup_saves(t.handle(), t.state(), vec![]).await.unwrap();
    assert_eq!((r.saved, r.empty, r.files, r.other_files), (2, 0, 5, 1));
    let chrono = t.game("Chrono.sfc").id;
    let b = list_save_backups(t.state(), chrono).unwrap();
    assert!(db::get_game(&t.state().db.lock().unwrap(), chrono).unwrap().has_saves);
    let mut files = b[0].files.clone();
    files.sort();
    assert_eq!(files, ["saves/Chrono.srm", "states/SNES/Chrono.sfc.1.bmp", "states/SNES/Chrono.sfc.1.state", "states/SNES/other core/Chrono.sfc.auto.state"]);
    let dir = PathBuf::from(save_backup_dir(t.state(), b[0].id).unwrap());
    assert!(dir.starts_with(t.data.path().join("save-backups")));
    assert_eq!(std::fs::read(dir.join("saves/Chrono.srm")).unwrap(), b"flat");
    // The save-state picture is served from the backup, and only listed pictures are.
    let shot = b[0].files.iter().position(|f| f.ends_with(".bmp")).unwrap();
    let save = b[0].files.iter().position(|f| f.ends_with(".srm")).unwrap();
    assert_eq!(backup_picture(&t.state(), &format!("/{}/{shot}", b[0].id)).unwrap().1, b"shot");
    assert!(backup_picture(&t.state(), &format!("/{}/{save}", b[0].id)).is_none());

    // Nothing new: no new copies. One changed save: one new copy.
    let r = backup_saves(t.handle(), t.state(), vec![]).await.unwrap();
    assert_eq!((r.saved, r.unchanged, r.other_files), (0, 2, 0));
    c.put("saves/Chrono.srm", "more progress");
    let r = backup_saves(t.handle(), t.state(), vec![chrono]).await.unwrap();
    assert_eq!((r.saved, r.unchanged), (1, 0));
    assert_eq!(list_save_backups(t.state(), chrono).unwrap().len(), 2);
    assert_eq!((c.card.files(), c.changes()), (before, 0), "a backup only reads");

    delete_save_backup(t.state(), b[0].id).unwrap();
    assert!(!dir.exists());
    assert_eq!(list_save_backups(t.state(), chrono).unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn backs_up_retroarch_and_drastic_names() {
    let (t, lib) = (TestApp::new(), TempDir::new());
    lib.put("gba/Quest.gba", "rom");
    lib.put("nds/Pocket.nds", "rom");
    scan(&t, &lib).await;
    let c = Console::start(Kind::Companion);
    connect(&t, &c, "Duo").await;
    for f in ["Quest.srm", "Quest.sav"] {
        c.put(&format!("saves/{GBA}/{f}"), f);
    }
    for f in ["Quest.state", "Quest.state.auto", "Quest.state2", "Quest.state2.png"] {
        c.put(&format!("states/{GBA}/{f}"), f);
    }
    c.put("saves/NDS/Pocket.dsv", "ds");
    c.put("states/NDS/Pocket_0.dss", "ds state");
    let r = backup_saves(t.handle(), t.state(), vec![]).await.unwrap();
    assert_eq!((r.saved, r.files, r.other_files), (2, 8, 0));
    let files = |name: &str| list_save_backups(t.state(), t.game(name).id).unwrap()[0].files.len();
    assert_eq!((files("Quest.gba"), files("Pocket.nds")), (6, 2));
}

/// Only what changed is downloaded, and the backup is whole all the same.
#[tokio::test(flavor = "multi_thread")]
async fn a_backup_downloads_only_what_changed() {
    let (t, lib) = (TestApp::new(), TempDir::new());
    lib.put("gba/Quest.gba", "rom");
    scan(&t, &lib).await;
    let c = Console::start(Kind::Companion);
    connect(&t, &c, "Duo").await;
    let put = |rel: &str, data: &str, age: u64| {
        c.put(rel, data);
        let f = std::fs::OpenOptions::new().write(true).open(c.card.path().join(rel)).unwrap();
        f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(age)).unwrap();
    };
    let (save, state, other) = (format!("saves/{GBA}/Quest.srm"), format!("states/{GBA}/Quest.state1"), format!("saves/{GBA}/Else.srm"));
    put(&save, "old", 9000);
    put(&state, "state", 9000);
    put(&other, "other", 9000);
    let asked = |n: usize| c.log.lock().unwrap()[n..].iter().filter_map(|l| l.strip_prefix("GET file ").map(String::from)).collect::<Vec<_>>();
    let now = || c.log.lock().unwrap().len();
    let backup = || backup_saves(t.handle(), t.state(), vec![]);
    backup().await.unwrap();
    assert_eq!(asked(0).len(), 3);

    let n = now();
    let r = backup().await.unwrap();
    assert_eq!((r.saved, r.unchanged, r.other_files, asked(n)), (0, 1, 0, vec![]));

    // The same size at another time.
    put(&save, "new", 5000);
    let n = now();
    let r = backup().await.unwrap();
    assert_eq!((r.saved, r.files, asked(n)), (1, 2, vec![save.clone()]));
    let id = t.game("Quest.gba").id;
    let newest = || PathBuf::from(save_backup_dir(t.state(), list_save_backups(t.state(), id).unwrap()[0].id).unwrap());
    assert_eq!((std::fs::read(newest().join(&save)).unwrap(), std::fs::read(newest().join(&state)).unwrap()), (b"new".to_vec(), b"state".to_vec()));

    // A copy that was changed on the PC does not count, even with the right size and time.
    let copy = newest().join(&save);
    let time = copy.metadata().unwrap().modified().unwrap();
    std::fs::write(&copy, "bad").unwrap();
    std::fs::OpenOptions::new().write(true).open(&copy).unwrap().set_modified(time).unwrap();
    let n = now();
    assert_eq!((backup().await.unwrap().saved, asked(n)), (1, vec![save.clone()]));
    assert_eq!(std::fs::read(newest().join(&save)).unwrap(), b"new");

    // What was written just now is not trusted yet: it can change again within the same second.
    put(&state, "fresh", 0);
    backup().await.unwrap();
    let n = now();
    assert_eq!((backup().await.unwrap().unchanged, asked(n)), (1, vec![state.clone()]));

    // Another handheld has its own copies.
    let d = Console::start(Kind::Companion);
    d.put(&other, "third");
    connect(&t, &d, "Other").await;
    assert_eq!(backup().await.unwrap().other_files, 1);
    connect(&t, &c, "Duo").await;
    let n = now();
    assert_eq!((backup().await.unwrap().other_files, asked(n)), (0, vec![state]));
}

#[tokio::test(flavor = "multi_thread")]
async fn restores_to_the_same_console_after_a_safety_copy() {
    let (t, _lib, id) = gba_app().await;
    let c = Console::start(Kind::TortOs);
    connect(&t, &c, "Brick").await;
    c.put("saves/Quest (USA).srm", "old progress");
    c.put(&format!("states/{GBA}/Quest (USA).gba.1.state"), "old state");
    backup_saves(t.handle(), t.state(), vec![id]).await.unwrap();
    let backup = list_save_backups(t.state(), id).unwrap()[0].id;

    c.put("saves/Quest (USA).srm", "new progress");
    c.put(&format!("states/{GBA}/Quest (USA).gba.auto.state"), "auto");
    let view = transfer(&t, backup, false).await;
    assert!(view.same_console && view.plan.writes.iter().all(|w| w.replaces));
    assert_eq!(c.card.read("saves/Quest (USA).srm"), b"old progress");
    assert!(!c.card.path().join(format!("states/{GBA}/Quest (USA).gba.auto.state")).exists(), "it would hide the restored save");

    let rows = list_save_backups(t.state(), id).unwrap();
    assert_eq!((rows.len(), rows[0].note.as_str()), (2, "before restore"));
    // And that copy can undo it.
    transfer(&t, rows[0].id, false).await;
    assert_eq!(c.card.read("saves/Quest (USA).srm"), b"new progress");
    assert_eq!(c.card.read(&format!("states/{GBA}/Quest (USA).gba.auto.state")), b"auto");
}

#[tokio::test(flavor = "multi_thread")]
async fn moves_a_save_between_tortos_layouts() {
    let (t, lib) = (TestApp::new(), TempDir::new());
    lib.put("snes/Chrono (USA).sfc", "rom");
    scan(&t, &lib).await;
    let id = t.game("Chrono (USA).sfc").id;
    let (flat, by_system) = (Console::start(Kind::TortOs), Console::start(Kind::TortOs));
    connect(&t, &flat, "Old").await;
    flat.put("saves/Chrono (USA).srm", "progress");
    flat.put("states/SNES/Chrono (USA).sfc.1.state", "state");
    backup_saves(t.handle(), t.state(), vec![id]).await.unwrap();
    let backup = list_save_backups(t.state(), id).unwrap()[0].id;

    connect(&t, &by_system, "New").await;
    by_system.put("roms/SNES/Chrono_(USA).zip", "the same game under another name");
    by_system.put("saves/SNES/Other.srm", "x");
    let view = transfer(&t, backup, true).await;
    assert!(!view.same_console && view.plan.states_possible);
    assert_eq!(by_system.card.read("saves/SNES/Chrono_(USA).srm"), b"progress");
    assert_eq!(by_system.card.read("states/SNES/Chrono_(USA).zip.1.state"), b"state");
    assert_eq!(flat.changes(), 0, "the source console is not touched");
}

#[tokio::test(flavor = "multi_thread")]
async fn converts_gba_saves_for_the_handheld_and_back() {
    let (t, _lib, id) = gba_app().await;
    let (brick, duo) = (Console::start(Kind::TortOs), Console::start(Kind::Companion));
    let brick_id = connect(&t, &brick, "Brick").await;
    brick.put(&format!("roms/{GBA}/Quest (USA).gba"), "rom");
    brick.put("saves/Quest (USA).srm", tortos_save(b"level 7"));
    backup_saves(t.handle(), t.state(), vec![id]).await.unwrap();
    let backup = list_save_backups(t.state(), id).unwrap()[0].id;

    connect(&t, &duo, "Duo").await;
    duo.put(&format!("roms/{GBA}/Quest (USA).gba"), "rom");
    duo.put(&format!("saves/{GBA}/Quest (USA).srm"), tortos_save(b"level 1"));
    duo.put(&format!("states/{GBA}/Quest (USA).state.auto"), "resumes level 1");
    let view = transfer(&t, backup, false).await;
    assert_eq!(view.plan.remove, [format!("states/{GBA}/Quest (USA).state.auto")]);
    assert_eq!(view.plan.writes[0].shown, "/sd/RetroArch/saves/VBA Next/Quest (USA).srm");
    // VBA Next keeps EEPROM behind 128 KB of flash; GBA DS wants just the chip.
    let srm = duo.card.read(&format!("saves/{GBA}/Quest (USA).srm"));
    assert_eq!((srm.len(), &srm[0x20000..0x20007]), (0x22000, &b"level 7"[..]));
    let sav = duo.card.read(&format!("saves/{GBA}/Quest (USA).sav"));
    assert_eq!((sav.len(), &sav[..7]), (0x2000, &b"level 7"[..]));
    assert!(!duo.card.path().join(format!("states/{GBA}/Quest (USA).state.auto")).exists());
    let kept = &list_save_backups(t.state(), id).unwrap()[0];
    assert_eq!((kept.note.as_str(), kept.files.len()), ("before restore", 2));

    // Play on, then take it back to the TortOS console.
    let mut played = srm;
    played[0x20000..0x20007].copy_from_slice(b"level 9");
    std::fs::remove_file(duo.card.path().join(format!("saves/{GBA}/Quest (USA).sav"))).unwrap();
    duo.put(&format!("saves/{GBA}/Quest (USA).srm"), played);
    backup_saves(t.handle(), t.state(), vec![id]).await.unwrap();
    let backup = list_save_backups(t.state(), id).unwrap()[0].id;
    assert_eq!(connect(&t, &brick, "Brick").await, brick_id);
    transfer(&t, backup, false).await;
    assert_eq!(brick.card.read("saves/Quest (USA).srm"), tortos_save(b"level 9"));
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_a_transfer_that_is_not_safe() {
    let (t, _lib, id) = gba_app().await;
    let (brick, old, duo) = (Console::start(Kind::TortOs), Console::start(Kind::OldCompanion), Console::start(Kind::Companion));
    connect(&t, &brick, "Brick").await;
    brick.put("saves/Quest (USA).srm", tortos_save(b"level 7"));
    backup_saves(t.handle(), t.state(), vec![id]).await.unwrap();
    let backup = list_save_backups(t.state(), id).unwrap()[0].id;

    connect(&t, &old, "Old companion").await;
    assert!(plan_transfer(t.state(), backup, false).await.err().unwrap().starts_with("Update the Retro Library Companion"));

    // An automatic state appeared after the list was shown.
    connect(&t, &duo, "Duo").await;
    let plan = plan_transfer(t.state(), backup, false).await.unwrap().plan;
    let writes: Vec<String> = plan.writes.iter().map(|w| w.shown.clone()).collect();
    duo.put(&format!("states/{GBA}/Quest (USA).state.auto"), "new");
    let r = apply_transfer(t.state(), backup, false, writes, plan.remove).await;
    assert!(r.err().unwrap().contains("have changed"));
    assert_eq!((old.changes(), duo.changes()), (0, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn imports_play_time() {
    let (t, lib) = (TestApp::new(), TempDir::new());
    lib.put("snes/Chrono.sfc", "rom");
    scan(&t, &lib).await;
    let c = Console::start(Kind::TortOs);
    connect(&t, &c, "Brick").await;
    std::fs::create_dir_all(c.card.path().join("states")).unwrap();
    let src = rusqlite::Connection::open(c.card.path().join("states/library.db")).unwrap();
    src.execute_batch(
        "CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT);
         INSERT INTO settings VALUES('sess.100.1.SFC\t/mnt/SDCARD/Roms/SNES/Chrono.sfc','60\tquit');
         INSERT INTO settings VALUES('sess.200.2.SFC\t/mnt/SDCARD/Roms/SNES/Chrono.sfc','120\tquit');
         INSERT INTO settings VALUES('sess.300.3.GBA\t/mnt/SDCARD/Roms/Game Boy Advance/X.gba','5\tquit');",
    )
    .unwrap();
    drop(src);
    for _ in 0..2 {
        let r = import_stats(t.state()).await.unwrap();
        assert_eq!((r.sessions, r.matched, r.unmatched_roms), (3, 2, vec!["X.gba".to_string()]));
        let g = t.game("Chrono.sfc");
        assert_eq!((g.play_seconds, g.play_sessions, g.last_played), (180, 2, Some(200)));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn adds_android_games() {
    let (t, lib, _) = gba_app().await;
    let (duo, brick) = (Console::start(Kind::Companion), Console::start(Kind::TortOs));
    let dev = connect(&t, &duo, "Duo").await;
    let apps = console_apps(t.state()).await.unwrap();
    assert_eq!(apps.iter().map(|a| (a.app.label.as_str(), a.app.game, a.in_library)).collect::<Vec<_>>(), [("Pocket Game", true, false), ("Mail", false, false)]);
    assert_eq!(import_console_apps(t.state(), vec!["com.game".into()]).await.unwrap(), 1);
    assert_eq!(import_console_apps(t.state(), vec!["com.game".into()]).await.unwrap(), 0, "only once");
    assert!(console_apps(t.state()).await.unwrap()[0].in_library);
    let g = t.game("com.game");
    assert_eq!((g.title.as_str(), g.system.as_deref(), &g.devices[..]), ("Pocket Game", Some("Android"), &[dev][..]));
    let cover = PathBuf::from(g.cover.unwrap());
    assert!(cover.starts_with(t.data.path()));
    assert_eq!(std::fs::read(cover).unwrap(), ICON);
    // It is not a file in the library folders: neither a scan nor a refresh drops it.
    assert_eq!(scan(&t, &lib).await.missing, 0);
    console_refresh(t.handle(), t.state()).await.unwrap();
    assert_eq!(t.game("com.game").devices, [dev]);
    connect(&t, &brick, "Brick").await;
    assert!(console_apps(t.state()).await.is_err(), "TortOS has no Android apps");
}

#[tokio::test(flavor = "multi_thread")]
async fn never_deletes_outside_the_data_folder() {
    let (t, _lib, id) = gba_app().await;
    let outside = TempDir::new();
    outside.put("saves/x.srm", "precious");
    t.state().db.lock().unwrap()
        .execute("INSERT INTO save_backups(game_id, device_id, created_at, dir, files, bytes, note) VALUES(?1, NULL, 1, ?2, 'saves/x.srm', 1, '')",
            rusqlite::params![id, outside.path().to_string_lossy()])
        .unwrap();
    let b = list_save_backups(t.state(), id).unwrap()[0].id;
    delete_save_backup(t.state(), b).unwrap();
    assert!(list_save_backups(t.state(), id).unwrap().is_empty());
    assert_eq!(outside.files(), ["saves/x.srm"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_walkthrough_stays_with_its_game() {
    let (t, lib, id) = gba_app().await;
    let guide = lib.put("in/my guide.txt", "go left");
    let g = attach_walkthrough(t.state(), id, guide.to_string_lossy().to_string()).unwrap();
    let copy = lib.path().join("gba/walkthroughs/Quest (USA).txt");
    assert_eq!(g.walkthrough.as_deref().map(Path::new), Some(copy.as_path()));
    // The scan finds it for a library that is new, and does not take it for a game.
    t.state().db.lock().unwrap().execute("UPDATE games SET walkthrough=NULL", []).unwrap();
    assert_eq!(scan(&t, &lib).await.found, 1);
    assert_eq!(t.game("Quest (USA).gba").walkthrough, g.walkthrough);

    assert!(remove_walkthrough(t.state(), id).unwrap().walkthrough.is_none());
    assert!(!copy.exists() && guide.exists(), "only the copy goes");
    scan(&t, &lib).await;
    assert!(t.game("Quest (USA).gba").walkthrough.is_none());
    assert!(attach_walkthrough(t.state(), id, lib.put("in/a.exe", "MZ").to_string_lossy().to_string()).is_err());
}

#[test]
fn covers_are_copied_into_the_library() {
    let t = TestApp::new();
    let src = TempDir::new();
    let pic = src.put("box.JPG", "picture");
    t.state().db.lock().unwrap().execute("INSERT INTO games(path,file_name,title,system,added_at) VALUES('p','p','p','SNES',0)", []).unwrap();
    let g = set_cover(t.state(), 1, pic.to_string_lossy().to_string()).unwrap();
    let copy = PathBuf::from(g.cover.unwrap());
    assert!(copy.starts_with(t.data.path().join("covers")) && copy.extension().unwrap() == "jpg");
    assert!(set_cover(t.state(), 1, String::new()).unwrap().cover.is_none());
    assert!(pic.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn nintendo_3ds_saves_go_by_title() {
    use crate::titles::tests::{make_cia, make_ncch, ID};
    const TID: &str = "00040000001BFB00";
    let (t, lib, c) = (TestApp::new(), TempDir::new(), Console::start(Kind::Companion));
    lib.put("3DS/My CIAs/Metroid (Europe).cia", make_cia(ID, &make_ncch(ID, false)));
    lib.put("3DS/My CIAs/Kart (Europe).cia", make_cia(0x0004_0000_0003_0700, &[0x5a; 0x200]));
    scan(&t, &lib).await;
    let (metroid, kart) = (t.game("Metroid (Europe).cia"), t.game("Kart (Europe).cia"));
    assert_eq!((metroid.system.as_deref(), metroid.title_id.as_deref(), metroid.encrypted), (Some("3DS"), Some(TID), false));
    assert_eq!((kart.title_id.as_deref(), kart.encrypted), (Some("0004000000030700"), true));

    connect(&t, &c, "Duo").await;
    let sent = send_to_console(t.handle(), t.state(), vec![metroid.id, kart.id]).await.unwrap();
    assert!(sent[0].note.as_ref().unwrap().contains("Install CIA") && sent[1].note.as_ref().unwrap().contains("encrypted"));
    assert!(c.card.files().contains(&"roms/3DS/Metroid (Europe).cia".to_string()));

    // What the game wrote, in folders; a state; and a game the library does not have.
    let save = format!("saves/3DS/{TID}/00000001/profile0/samus.bmssv");
    let (meta, st) = (format!("saves/3DS/{TID}/00000001.metadata"), format!("states/3DS/{TID}.01.cst"));
    c.put(&save, "day 1");
    c.put(&meta, "meta");
    c.put(&st, "state 1");
    c.put("saves/3DS/0004000000033600/00000001/zelda", "other");
    let r = backup_saves(t.handle(), t.state(), vec![]).await.unwrap();
    assert_eq!((r.saved, r.files, r.other_files, r.notes.len()), (1, 3, 1, 0));
    let b = list_save_backups(t.state(), metroid.id).unwrap().remove(0);
    let mut files = b.files.clone();
    files.sort();
    assert_eq!(files, [meta.clone(), save.clone(), st.clone()]);
    assert_eq!(backup_saves(t.handle(), t.state(), vec![metroid.id]).await.unwrap().unchanged, 1);

    // Played on: a file changed and one more appeared. The backup comes back exactly, the state only when asked for.
    c.put(&save, "day 2");
    c.put(&st, "state 2");
    let extra = format!("saves/3DS/{TID}/00000001/profile1/new");
    c.put(&extra, "x");
    let v = transfer(&t, b.id, false).await;
    assert_eq!(v.plan.remove, [extra.clone()]);
    assert_eq!((c.card.read(&save), c.card.read(&st)), (b"day 1".to_vec(), b"state 2".to_vec()));
    assert!(!c.card.path().join(&extra).exists());
    assert_eq!(c.card.read("saves/3DS/0004000000033600/00000001/zelda"), b"other");
    let kept = list_save_backups(t.state(), metroid.id).unwrap().remove(0);
    assert_eq!((kept.note.as_str(), kept.files.len()), ("before restore", 4));

    // Another handheld with the same emulator, without the save.
    let c2 = Console::start(Kind::Companion);
    connect(&t, &c2, "Second").await;
    let v = transfer(&t, b.id, true).await;
    assert_eq!(v.plan.writes.len(), 3);
    assert_eq!((c2.card.read(&save), c2.card.read(&st)), (b"day 1".to_vec(), b"state 1".to_vec()));

    // Consoles that have no Azahar are refused before anything is written.
    for kind in [Kind::TortOs, Kind::OldCompanion] {
        let c = Console::start(kind);
        connect(&t, &c, if kind == Kind::TortOs { "Other" } else { "Other Android" }).await;
        assert!(plan_transfer(t.state(), b.id, false).await.is_err());
        let r = backup_saves(t.handle(), t.state(), vec![metroid.id]).await;
        assert!(r.map_or(true, |r| r.saved == 0 && r.notes.len() == 1));
        assert_eq!(c.changes(), 0);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn psp_saves_go_by_disc_id() {
    use crate::psp::tests::{make_cso, make_iso};
    let (t, lib, c) = (TestApp::new(), TempDir::new(), Console::start(Kind::Companion));
    lib.put("PSP/MediEvil (Europe).cso", make_cso(&make_iso("UCES00422"), 2048, 0));
    lib.put("PSP/Ridge Racer 2.iso", make_iso("UCES00423"));
    lib.put("PSP/Packed.chd", "MComprHD");
    scan(&t, &lib).await;
    let (evil, chd) = (t.game("MediEvil (Europe).cso"), t.game("Packed.chd"));
    assert_eq!((evil.system.as_deref(), evil.title_id.as_deref(), chd.title_id.as_deref()), (Some("PSP"), Some("UCES00422"), None));
    connect(&t, &c, "Duo").await;

    // Two save slots and a state with its picture; another game of the library next to them.
    let (a, b) = ("saves/PSP/UCES00422DATA00/DATA.BIN", "saves/PSP/UCES00422DATA01/DATA.BIN");
    for (p, d) in [(a, "slot 0"), (b, "slot 1"), ("states/PSP/UCES00422_1.00_0.ppst", "state"), ("states/PSP/UCES00422_1.00_0.jpg", "jpg"), ("saves/PSP/UCES00423RR/R.BIN", "race")] {
        c.put(p, d);
    }
    let r = backup_saves(t.handle(), t.state(), vec![evil.id, chd.id]).await.unwrap();
    assert_eq!((r.saved, r.files, r.empty, r.notes.len()), (1, 4, 1, 1), "{:?}", r.notes);
    assert!(r.notes[0].contains("Packed.chd"));
    let bk = list_save_backups(t.state(), evil.id).unwrap().remove(0);
    let jpg = bk.files.iter().position(|f| f.ends_with(".jpg")).unwrap();
    assert_eq!(backup_picture(&t.state(), &format!("/{}/{jpg}", bk.id)).unwrap().1, b"jpg");

    c.put(a, "worse");
    c.put("saves/PSP/UCES00422DATA00/STRAY", "x");
    c.put("saves/PSP/UCES00422DATA02/DATA.BIN", "newer slot");
    let v = transfer(&t, bk.id, false).await;
    assert_eq!(v.plan.remove, ["saves/PSP/UCES00422DATA00/STRAY"]);
    assert_eq!((c.card.read(a), c.card.read("saves/PSP/UCES00422DATA02/DATA.BIN")), (b"slot 0".to_vec(), b"newer slot".to_vec()));
    assert_eq!(c.card.read("saves/PSP/UCES00423RR/R.BIN"), b"race");

    let old = Console::start(Kind::OldCompanion);
    connect(&t, &old, "Old").await;
    assert!(plan_transfer(t.state(), bk.id, false).await.is_err());
    assert_eq!(old.changes(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn joins_the_tracks_of_discs() {
    let (t, lib) = (TestApp::new(), TempDir::new());
    for d in ["Zero (Disc 1)", "Zero (Disc 2)"] {
        lib.put(&format!("Saturn/{d}/{d} (Track 1).bin"), vec![1; 2352 * 3]);
        lib.put(&format!("Saturn/{d}/{d} (Track 2).bin"), vec![2; 2352 * 2]);
        lib.put(&format!("Saturn/{d}/{d}.cue"), format!("FILE \"{d} (Track 1).bin\" BINARY\n  TRACK 01 MODE1/2352\n    INDEX 01 00:00:00\n\
            FILE \"{d} (Track 2).bin\" BINARY\n  TRACK 02 AUDIO\n    INDEX 01 00:00:01\n"));
    }
    lib.put("Saturn/Single.chd", "x");
    scan(&t, &lib).await;
    // Both discs are one game.
    let id = t.game("Zero.m3u").id;
    let disc = |f: &str| JoinDisc { id, path: lib.path().join("Saturn").join(f).to_string_lossy().to_string() };
    let (a, b) = ("Zero (Disc 1)/Zero (Disc 1)", "Zero (Disc 2)/Zero (Disc 2)");
    t.state().db.lock().unwrap().execute("UPDATE games SET rating=5, cover='c.png'", []).unwrap();
    let p = join_plan(t.state(), vec![]).await.unwrap();
    assert_eq!(p.items.iter().map(|i| (i.id, i.file.as_str(), i.tracks, i.bytes, i.kind, i.old_files)).collect::<Vec<_>>(),
        [(id, "Zero (Disc 1).cue", 2, 2352 * 5, discs::Job::Join, 3), (id, "Zero (Disc 2).cue", 2, 2352 * 5, discs::Job::Join, 3)]);
    let one = join_plan(t.state(), vec![t.game("Single.chd").id]).await.unwrap();
    assert_eq!((one.items.len(), one.skipped.len()), (0, 1));

    let r = join_tracks(t.handle(), t.state(), vec![disc(&format!("{a}.cue"))], OldTracks::Keep).await.unwrap();
    assert_eq!((r.done, r.cancelled, r.problems), (1, false, vec![]));
    let r = join_tracks(t.handle(), t.state(), vec![disc(&format!("{b}.cue"))], OldTracks::Move).await.unwrap();
    assert_eq!((r.done, r.problems, r.deleted_files), (1, vec![], 0));
    assert_eq!(lib.read("Saturn/Zero (Disc 2)/Zero (Disc 2)_mixed.bin").len(), 2352 * 5);
    let files = lib.files();
    assert!(files.contains(&"Saturn/Zero (Disc 1)/Zero (Disc 1).cue".to_string()), "kept unless asked: {files:?}");
    assert!(files.contains(&"Saturn/Zero (Disc 2)/.original/Zero (Disc 2) (Track 1).bin".to_string()), "{files:?}");

    let same = |t: &TestApp| {
        let g = t.game("Zero.m3u");
        assert_eq!((g.id, g.rating, g.cover.as_deref()), (id, 5, Some("c.png")));
        assert_eq!(lib.read("Saturn/Zero.m3u"), format!("{a}_mixed.cue\n{b}_mixed.cue\n").as_bytes());
    };
    same(&t);
    let r = scan_library(t.handle(), t.state()).await.unwrap();
    assert_eq!((r.found, r.added, r.removed, r.missing), (2, 0, 0, 0), "{files:?}");
    same(&t);

    // The old tracks can go later, from both places.
    let p = join_plan(t.state(), vec![]).await.unwrap();
    assert_eq!(p.already, 2);
    assert_eq!(p.items.iter().map(|i| (i.id, i.kind, i.old_bytes)).collect::<Vec<_>>(), [(id, discs::Job::Tracks, 2352 * 5), (id, discs::Job::Tracks, 2352 * 5)]);
    let r = join_tracks(t.handle(), t.state(), vec![disc(&format!("{a}_mixed.cue")), disc(&format!("{b}_mixed.cue"))], OldTracks::Delete).await.unwrap();
    assert_eq!((r.done, r.deleted_files, r.deleted_bytes, r.problems), (2, 6, 2352 * 10, vec![]));
    assert_eq!(lib.files(), ["Saturn/Single.chd", "Saturn/Zero (Disc 1)/Zero (Disc 1)_mixed.bin", "Saturn/Zero (Disc 1)/Zero (Disc 1)_mixed.cue",
        "Saturn/Zero (Disc 2)/Zero (Disc 2)_mixed.bin", "Saturn/Zero (Disc 2)/Zero (Disc 2)_mixed.cue", "Saturn/Zero.m3u"]);
    same(&t);
    assert!(join_plan(t.state(), vec![]).await.unwrap().items.is_empty());
    let r = join_tracks(t.handle(), t.state(), vec![disc("Single.chd")], OldTracks::Keep).await;
    assert!(r.err().unwrap().contains("is not a disc of"));
}

#[tokio::test(flavor = "multi_thread")]
async fn converts_clone_cd_images() {
    let (t, lib, c) = (TestApp::new(), TempDir::new(), Console::start(Kind::TortOs));
    lib.put("Saturn/Blue.ccd", "[Disc]\nSessions=1\n[Entry 0]\nPoint=0x01\nControl=0x00\nPLBA=0\n");
    lib.put("Saturn/Blue.img", vec![5; 2352 * 3]);
    lib.put("Saturn/Blue.sub", vec![0; 96 * 3]);
    scan(&t, &lib).await;
    let id = t.game("Blue.ccd").id;
    let p = join_plan(t.state(), vec![]).await.unwrap();
    assert_eq!(p.items.iter().map(|i| (i.id, i.tracks, i.kind, i.old_files)).collect::<Vec<_>>(), [(id, 1, discs::Job::Join, 3)]);
    let r = join_tracks(t.handle(), t.state(), vec![JoinDisc { id, path: p.items[0].path.clone() }], OldTracks::Keep).await.unwrap();
    assert_eq!((r.done, r.problems), (1, vec![]));
    // The library stays with the new image although the .ccd is still there, and sends that one.
    let r = scan_library(t.handle(), t.state()).await.unwrap();
    assert_eq!((r.found, r.added, r.removed), (1, 0, 0));
    assert_eq!(t.game("Blue_mixed.cue").id, id);
    connect(&t, &c, "Brick").await;
    assert!(send_to_console(t.handle(), t.state(), vec![id]).await.unwrap()[0].ok);
    assert_eq!(c.card.files(), ["roms/Saturn/Blue_mixed/Blue_mixed.bin", "roms/Saturn/Blue_mixed/Blue_mixed.cue"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn notices_a_console_that_is_gone() {
    let (t, lib, id) = gba_app().await;
    lib.put("gba/Other.gba", "rom");
    scan(&t, &lib).await;
    let other = t.game("Other.gba").id;
    assert!(console_check(t.state()).await.is_err(), "not connected");
    let c = Console::start(Kind::TortOs);
    connect(&t, &c, "Brick").await;
    assert_eq!(console_check(t.state()).await.unwrap(), hare::Health::Ok);

    c.reopened.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(console_check(t.state()).await.unwrap(), hare::Health::Denied);
    let r = send_to_console(t.handle(), t.state(), vec![id, other]).await.unwrap();
    assert!(r[0].error.as_ref().unwrap().contains("access denied"));
    assert_eq!(r[1].error.as_deref(), Some("Not sent: the console has a new PIN"));

    // Nobody listens there.
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    t.state().console.lock().await.as_mut().unwrap().1.base = format!("http://{free}");
    assert_eq!(console_check(t.state()).await.unwrap(), hare::Health::Offline);
}

#[tokio::test(flavor = "multi_thread")]
async fn tells_what_is_on_the_console() {
    let (t, lib, c) = (TestApp::new(), TempDir::new(), Console::start(Kind::TortOs));
    for g in ["Carpet_mixed", "Zero_mixed", "Doom_mixed"] {
        lib.put(&format!("Saturn/{g}/{g}.bin"), "data");
        lib.put(&format!("Saturn/{g}/{g}.cue"), format!("FILE \"{g}.bin\" BINARY\n"));
    }
    scan(&t, &lib).await;
    for f in ["Carpet_mixed.cue", "Carpet_mixed.bin", "Zero_mixed.bin", "Doom.cue", "Doom.bin", "Quake.chd", "notes.txt"] {
        c.put(&format!("roms/Saturn/{f}"), "x");
    }
    connect(&t, &c, "Brick").await;
    let r = console_refresh(t.handle(), t.state()).await.unwrap();
    assert_eq!((r.found, r.incomplete), (1, vec![t.game("Zero_mixed.cue").title]));
    let mut unknown = r.unknown;
    unknown.sort();
    assert_eq!(unknown, ["Saturn/Doom.cue (here it is Doom_mixed.cue)", "Saturn/Quake.chd"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bad_cover_does_not_fail_the_game() {
    let (t, lib, id) = gba_app().await;
    let c = Console::start(Kind::TortOs);
    let dev = connect(&t, &c, "Brick").await;
    let cover = lib.put("broken.jpg", "not a picture");
    t.state().db.lock().unwrap().execute("UPDATE games SET cover=?1", [cover.to_string_lossy()]).unwrap();
    let r = send_to_console(t.handle(), t.state(), vec![id]).await.unwrap();
    assert!(r[0].ok && r[0].note.as_ref().unwrap().contains("cover was not sent"), "{:?}", r[0].error);
    assert_eq!(t.game("Quest (USA).gba").devices, [dev]);
}

#[tokio::test(flavor = "multi_thread")]
async fn finds_games_in_their_own_folders_on_the_console() {
    let (t, lib, c) = (TestApp::new(), TempDir::new(), Console::start(Kind::TortOs));
    for d in ["a/Saturn/Road", "b/Saturn/Road"] {
        lib.put(&format!("{d}/Road_mixed.bin"), "data");
        lib.put(&format!("{d}/Road_mixed.cue"), "FILE \"Road_mixed.bin\" BINARY\n");
    }
    lib.put("a/Saturn/Carpet.chd", "x");
    scan(&t, &lib).await;
    for f in ["Road/Road_mixed.cue", "Road/Road_mixed.bin", "Other/keep.chd", "Carpet.chd"] {
        c.put(&format!("roms/Saturn/{f}"), "x");
    }
    let dev = connect(&t, &c, "Brick").await;
    let on = |t: &TestApp| -> Vec<(i64, String)> {
        let all = db::list_games(&t.state().db.lock().unwrap()).unwrap();
        all.into_iter().filter(|g| g.devices.contains(&dev)).map(|g| (g.id, g.file_name)).collect()
    };
    let r = console_refresh(t.handle(), t.state()).await.unwrap();
    assert_eq!((r.found, r.incomplete.len(), r.unknown), (2, 0, vec!["Saturn/Other/keep.chd".to_string()]), "a file twice in the library counts once");

    // The copy that was marked stays the marked one.
    let roads: Vec<i64> = db::list_games(&t.state().db.lock().unwrap()).unwrap().into_iter().filter(|g| g.file_name == "Road_mixed.cue").map(|g| g.id).collect();
    for id in &roads {
        set_on_device(t.state(), roads.clone(), dev, false).unwrap();
        set_on_device(t.state(), vec![*id], dev, true).unwrap();
        console_refresh(t.handle(), t.state()).await.unwrap();
        assert_eq!(on(&t).into_iter().filter(|g| g.1 == "Road_mixed.cue").map(|g| g.0).collect::<Vec<_>>(), [*id]);
    }

    let marked = on(&t).into_iter().find(|g| g.1 == "Road_mixed.cue").unwrap().0;
    let r = remove_from_console(t.state(), vec![marked]).await.unwrap();
    assert_eq!((r.removed, r.files, r.errors.len()), (1, 2, 0));
    assert_eq!(c.card.files(), ["roms/Saturn/Carpet.chd", "roms/Saturn/Other/keep.chd"]);
    assert!(!c.card.path().join("roms/Saturn/Road").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_game_twice_in_the_library_is_backed_up_once() {
    let (t, lib, c) = (TestApp::new(), TempDir::new(), Console::start(Kind::TortOs));
    lib.put("a/Saturn/Road/Road.chd", "x");
    lib.put("b/Saturn/Road/Road.chd", "x");
    scan(&t, &lib).await;
    let dev = connect(&t, &c, "Brick").await;
    let ids: Vec<i64> = db::list_games(&t.state().db.lock().unwrap()).unwrap().iter().map(|g| g.id).collect();
    assert_eq!(ids.len(), 2);
    for f in ["saves/Road.srm", "states/Saturn/Road.chd.1.bmp", "states/Saturn/Road.chd.1.state", "states/Saturn/Road.chd.auto.bmp", "states/Saturn/Road.chd.auto.state"] {
        c.put(f, format!("first {f}"));
    }
    let r = backup_saves(t.handle(), t.state(), ids.clone()).await.unwrap();
    assert_eq!((r.saved, r.unchanged, r.files), (1, 0, 5));
    let list = |id: i64| list_save_backups(t.state(), id).unwrap();
    assert_eq!((list(ids[0]).len(), list(ids[1]).len(), list(ids[0])[0].id), (1, 1, list(ids[1])[0].id));
    for id in &ids {
        let r = backup_saves(t.handle(), t.state(), vec![*id]).await.unwrap();
        assert_eq!((r.saved, r.unchanged, r.unchanged_since), (0, 1, Some(list(*id)[0].created_at)));
    }

    // Only the automatic state changed.
    c.put("states/Saturn/Road.chd.auto.bmp", "second");
    c.put("states/Saturn/Road.chd.auto.state", "second");
    assert_eq!(backup_saves(t.handle(), t.state(), vec![]).await.unwrap().saved, 1);
    let rows = list(ids[1]);
    let names = |b: &SaveBackup, at: &[usize]| { let mut v: Vec<String> = at.iter().map(|i| b.files[*i].rsplit('/').next().unwrap().to_string()).collect(); v.sort(); v };
    assert_eq!(names(&rows[0], rows[0].changed.as_ref().unwrap()), ["Road.chd.auto.bmp", "Road.chd.auto.state"]);
    assert_eq!(names(&rows[1], &rows[1].same), ["Road.chd.1.bmp", "Road.chd.1.state", "Road.srm"]);
    assert!(rows[1].changed.is_none() && !rows[0].identical && rows[0].same.is_empty());

    // What did not change is stored once: a change to one name shows under the other.
    let dirs: Vec<PathBuf> = rows.iter().map(|b| PathBuf::from(save_backup_dir(t.state(), b.id).unwrap())).collect();
    let file = |i: usize, f: &str| dirs[i].join(f);
    std::fs::write(file(0, "states/Saturn/Road.chd.1.bmp"), "poked").unwrap();
    assert_eq!(std::fs::read(file(1, "states/Saturn/Road.chd.1.bmp")).unwrap(), b"poked");
    std::fs::write(file(0, "states/Saturn/Road.chd.1.bmp"), "first states/Saturn/Road.chd.1.bmp").unwrap();
    assert_eq!(std::fs::read(file(1, "states/Saturn/Road.chd.auto.state")).unwrap(), b"first states/Saturn/Road.chd.auto.state");
    // Deleting the older one leaves the newer one whole.
    delete_save_backup(t.state(), rows[1].id).unwrap();
    assert_eq!(saves::walk(&dirs[0]).len(), 5);
    assert_eq!(std::fs::read(file(0, "saves/Road.srm")).unwrap(), b"first saves/Road.srm");

    // A copy made by an earlier version, for the other library entry and without hashes.
    let twin = dirs[0].with_file_name("20200101-000000");
    for (rel, p) in saves::walk(&dirs[0]) {
        let to = saves::local_path(&twin, &rel);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(p, to).unwrap();
    }
    let files = list(ids[0])[0].files.join("\n");
    t.state().db.lock().unwrap()
        .execute("INSERT INTO save_backups(game_id, device_id, created_at, dir, files, bytes, note) VALUES(?1,?2,5,?3,?4,1,'')",
            rusqlite::params![ids[1], dev, twin.to_string_lossy(), files])
        .unwrap();
    let rows = list(ids[0]);
    assert_eq!((rows.len(), rows[0].identical, rows[1].identical), (2, true, false));
}

/// Two discs, each in a folder of its own as Redump sets are, that an earlier version kept as two games.
async fn two_disc_app() -> (TestApp, TempDir, i64) {
    let (t, lib) = (TestApp::new(), TempDir::new());
    for d in ["Epic (USA) (Disc 1)", "Epic (USA) (Disc 2)"] {
        lib.put(&format!("psx/{d}/{d}.cue"), format!("FILE \"{d}.bin\" BINARY\n"));
        lib.put(&format!("psx/{d}/{d}.bin"), format!("data of {d}"));
        let cue = lib.path().join(format!("psx/{d}/{d}.cue"));
        t.state().db.lock().unwrap()
            .execute("INSERT INTO games(path,file_name,title,system,added_at) VALUES(?1,?2,'Epic','PlayStation',7)", [cue.to_string_lossy().to_string(), format!("{d}.cue")])
            .unwrap();
    }
    let (one, two) = (t.game("Epic (USA) (Disc 1).cue").id, t.game("Epic (USA) (Disc 2).cue").id);
    set_game_tags(t.state(), one, vec!["rpg".into()]).unwrap();
    set_game_tags(t.state(), two, vec!["rpg".into(), "long".into()]).unwrap();
    t.state().db.lock().unwrap().execute_batch("UPDATE games SET rating=4, notes='stuck', status='playing' WHERE file_name LIKE '%Disc 2%'").unwrap();
    (t, lib, one)
}

#[tokio::test(flavor = "multi_thread")]
async fn discs_become_one_game_that_keeps_what_was_known() {
    let (t, lib, one) = two_disc_app().await;
    lib.put("psx/Epic (USA) (Disc 1)/Epic (USA) (Disc 1).png", "cover");
    let r = scan(&t, &lib).await;
    assert_eq!((r.found, r.added, r.removed, r.missing), (1, 0, 0, 0), "{r:?}");
    let g = t.game("Epic (USA).m3u");
    assert_eq!((g.id, g.title.as_str(), g.rating, g.status.as_str(), g.notes.as_str()), (one, "Epic", 4, "playing", "stuck"));
    let mut tags = g.tags.clone();
    tags.sort();
    assert_eq!(tags, ["long", "rpg"]);
    assert!(g.cover.unwrap().ends_with("(Disc 1).png") && g.size > 60, "the size is that of all files");
    let list = "psx/Epic (USA).m3u";
    let text = "Epic (USA) (Disc 1)/Epic (USA) (Disc 1).cue\nEpic (USA) (Disc 2)/Epic (USA) (Disc 2).cue\n";
    assert_eq!(lib.read(list), text.as_bytes());

    // Again: nothing new. Another image of a disc: the playlist follows.
    let r = scan(&t, &lib).await;
    assert_eq!((r.found, r.added, r.removed, r.missing), (1, 0, 0, 0));
    lib.put("psx/Epic (USA) (Disc 2)/Epic (USA) (Disc 2).chd", "x");
    scan(&t, &lib).await;
    assert_eq!(lib.read(list), text.replace("(Disc 2).cue", "(Disc 2).chd").as_bytes());
    assert_eq!(t.game("Epic (USA).m3u").id, one);

    // One that somebody changed is theirs, and stays as it is.
    lib.put(list, format!("# mine\n{text}"));
    let r = scan(&t, &lib).await;
    assert_eq!((r.found, r.added), (1, 0));
    assert_eq!(lib.read(list), format!("# mine\n{text}").as_bytes());
    lib.put(list, "something else.chd\n");
    scan(&t, &lib).await;
    assert_eq!(lib.read(list), b"something else.chd\n");

    // Without a disc there is no set, and the app takes its own playlist away.
    std::fs::remove_file(lib.path().join(list)).unwrap();
    scan(&t, &lib).await;
    assert!(lib.files().contains(&list.to_string()));
    std::fs::remove_dir_all(lib.path().join("psx/Epic (USA) (Disc 2)")).unwrap();
    scan(&t, &lib).await;
    assert!(!lib.files().contains(&list.to_string()));
    t.game("Epic (USA) (Disc 1).cue");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_game_on_two_discs_gets_its_own_folder_on_the_console() {
    let (t, lib, one) = two_disc_app().await;
    let c = Console::start(Kind::TortOs);
    let dev = connect(&t, &c, "Brick").await;
    set_on_device(t.state(), vec![one], dev, true).unwrap();
    // The discs were sent by themselves by an earlier version, and played.
    for d in ["Epic (USA) (Disc 1)", "Epic (USA) (Disc 2)"] {
        c.put(&format!("roms/PlayStation/{d}.cue"), "old");
        c.put(&format!("roms/PlayStation/{d}.bin"), "old");
    }
    c.put("roms/PlayStation/Other.chd", "x");
    c.put("saves/Epic (USA) (Disc 1).srm", "progress");
    scan(&t, &lib).await;
    let r = backup_saves(t.handle(), t.state(), vec![one]).await.unwrap();
    assert_eq!((r.saved, r.files), (1, 1), "saves of a disc belong to the game");

    // They count as the game, and can be deleted without sending anything first.
    let loose = c.card.files();
    set_on_device(t.state(), vec![one], dev, false).unwrap();
    let on = console_refresh(t.handle(), t.state()).await.unwrap();
    assert_eq!((on.found, on.incomplete.len(), on.loose, t.game("Epic (USA).m3u").devices), (1, 0, vec!["Epic".to_string()], vec![dev]));
    let r = remove_from_console(t.state(), vec![one]).await.unwrap();
    assert_eq!((r.removed, r.files, r.errors.len()), (1, 4, 0));
    assert_eq!(c.card.files(), ["roms/PlayStation/Other.chd", "saves/Epic (USA) (Disc 1).srm"]);
    loose.iter().filter(|f| f.contains("roms/PlayStation/Epic")).for_each(|f| c.put(f, "old"));

    let r = send_to_console(t.handle(), t.state(), vec![one]).await.unwrap();
    assert!(r[0].ok && r[0].note.as_ref().unwrap().contains("by themselves"), "{:?} {:?}", r[0].error, r[0].note);
    let own = |c: &Console| c.card.files().into_iter().filter(|f| f.starts_with("roms/PlayStation/Epic (USA)/")).collect::<Vec<_>>();
    let there = ["(Disc 1)/Epic (USA) (Disc 1).bin", "(Disc 1)/Epic (USA) (Disc 1).cue", "(Disc 2)/Epic (USA) (Disc 2).bin", "(Disc 2)/Epic (USA) (Disc 2).cue"];
    let mut want: Vec<String> = there.iter().map(|f| format!("roms/PlayStation/Epic (USA)/Epic (USA) {f}")).collect();
    want.push("roms/PlayStation/Epic (USA)/Epic (USA).m3u".into());
    assert_eq!(own(&c), want);
    let made: Vec<String> = c.log.lock().unwrap().iter().filter(|l| l.contains("mkdir")).cloned().collect();
    let first = |f: &str| made.iter().position(|l| l.ends_with(f)).unwrap();
    assert!(first("/Epic (USA)") < first("/Epic (USA) (Disc 1)"), "a folder before what is in it: {made:?}");

    let on = console_refresh(t.handle(), t.state()).await.unwrap();
    assert_eq!((on.found, on.incomplete.len(), on.unknown), (1, 0, vec!["PlayStation/Other.chd".to_string()]));

    // The save of disc 1 goes to the name the game has now.
    let b = list_save_backups(t.state(), one).unwrap()[0].id;
    let v = transfer(&t, b, true).await;
    assert_eq!(v.plan.writes.iter().map(|w| w.to.as_str()).collect::<Vec<_>>(), ["saves/Epic (USA).srm"]);
    assert_eq!(c.card.read("saves/Epic (USA).srm"), b"progress");
    std::fs::remove_file(c.card.path().join("saves/Epic (USA).srm")).unwrap();

    // Deleting clears the loose discs away too; sent again, it is clean.
    let r = remove_from_console(t.state(), vec![one]).await.unwrap();
    assert_eq!((r.removed, r.files, r.errors.len()), (1, 9, 0));
    assert_eq!(c.card.files(), ["roms/PlayStation/Other.chd", "saves/Epic (USA) (Disc 1).srm"]);
    assert!(send_to_console(t.handle(), t.state(), vec![one]).await.unwrap()[0].note.is_none());
    assert_eq!(own(&c), want);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_game_that_is_there_already_stays_where_it_is() {
    let (t, lib) = (TestApp::new(), TempDir::new());
    lib.put("Saturn/Road.cue", "FILE \"Road.bin\" BINARY\n");
    lib.put("Saturn/Road.bin", "new");
    lib.put("Saturn/Wipe....cue", "FILE \"Wipe.bin\" BINARY\n");
    lib.put("Saturn/Wipe.bin", "w");
    lib.put("Saturn/Wipe....png", "\u{89}PNG");
    scan(&t, &lib).await;
    let id = t.game("Road.cue").id;
    for at in ["", "By hand/"] {
        let c = Console::start(Kind::TortOs);
        c.put(&format!("roms/Saturn/{at}Road.cue"), "old");
        c.put(&format!("roms/Saturn/{at}Road.bin"), "old");
        connect(&t, &c, &format!("Console {at}")).await;
        console_refresh(t.handle(), t.state()).await.unwrap();
        assert!(send_to_console(t.handle(), t.state(), vec![id]).await.unwrap()[0].ok);
        assert_eq!(c.card.files(), [format!("roms/Saturn/{at}Road.bin"), format!("roms/Saturn/{at}Road.cue")]);
        assert_eq!(c.card.read(&format!("roms/Saturn/{at}Road.bin")), b"new");
    }
    // A card drops dots at the end of a folder's name; the cover goes by that name.
    let c = Console::start(Kind::TortOs);
    connect(&t, &c, "Other").await;
    assert!(send_to_console(t.handle(), t.state(), vec![t.game("Wipe....cue").id]).await.unwrap()[0].ok);
    assert_eq!(c.card.files(), ["roms/Saturn/.media/Wipe.png", "roms/Saturn/Wipe/Wipe....cue", "roms/Saturn/Wipe/Wipe.bin"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn discs_put_together_by_hand() {
    let (t, lib, c) = (TestApp::new(), TempDir::new(), Console::start(Kind::TortOs));
    // The second disc has only a digit at the end, like the second part of a game.
    for d in ["xeno_rus", "xeno_rus2"] {
        lib.put(&format!("PS1/Xeno/{d}.bin"), "data");
        lib.put(&format!("PS1/Xeno/{d}.CUE"), format!("FILE \"{d}.bin\" BINARY\n"));
    }
    lib.put("PS1/Other/Alone.chd", "x");
    lib.put("gba/Quest.gba", "rom");
    assert_eq!(scan(&t, &lib).await.found, 4);
    let (one, two, alone) = (t.game("xeno_rus.CUE").id, t.game("xeno_rus2.CUE").id, t.game("Alone.chd").id);
    update_game(t.state(), two, db::GamePatch { rating: Some(5), ..Default::default() }).unwrap();
    let combine = |ids: &[i64], name: &str| combine_discs(t.state(), ids.to_vec(), name.into());

    assert!(combine(&[one], "X").unwrap_err().contains("at least two"));
    assert!(combine(&[one, two], "a/b").unwrap_err().contains("name"));
    assert!(combine(&[one, t.game("Quest.gba").id], "X").unwrap_err().contains("different systems"));
    lib.put("PS1/Xeno/Mine.m3u", "");
    assert!(combine(&[one, two], "Mine").unwrap_err().contains("already"));
    std::fs::remove_file(lib.path().join("PS1/Xeno/Mine.m3u")).unwrap();

    combine(&[one, two], "Xeno (RUS)").unwrap();
    let check = |t: &TestApp| {
        let g = t.game("Xeno (RUS).m3u");
        assert_eq!((g.id, g.title.as_str(), g.rating, g.combined, g.discs, g.missing), (one, "Xeno", 5, true, 2, false));
        assert_eq!(lib.read("PS1/Xeno/Xeno (RUS).m3u"), b"xeno_rus.CUE\nxeno_rus2.CUE\n");
        g.size
    };
    let size = check(&t);
    // Scans keep it.
    for _ in 0..2 {
        let r = scan_library(t.handle(), t.state()).await.unwrap();
        assert_eq!((r.found, r.added, r.removed, r.missing), (3, 0, 0, 0));
        assert!(check(&t) > 0 && size > 0);
    }
    connect(&t, &c, "Brick").await;
    assert!(send_to_console(t.handle(), t.state(), vec![one]).await.unwrap()[0].ok);
    assert_eq!(c.card.files(), ["Xeno (RUS).m3u", "xeno_rus.CUE", "xeno_rus.bin", "xeno_rus2.CUE", "xeno_rus2.bin"].map(|f| format!("roms/PlayStation/Xeno (RUS)/{f}")));

    split_discs(t.state(), one).unwrap();
    assert!(!lib.path().join("PS1/Xeno/Xeno (RUS).m3u").exists());
    let r = scan_library(t.handle(), t.state()).await.unwrap();
    assert_eq!((r.found, r.added, r.removed, r.missing), (4, 0, 0, 0));
    let (a, b) = (t.game("xeno_rus.CUE"), t.game("xeno_rus2.CUE"));
    assert_eq!((a.id, a.rating, a.combined, a.discs, a.title.as_str(), b.rating, b.title.as_str()), (one, 5, false, 0, "xeno rus", 0, "xeno rus2"));
    assert!(split_discs(t.state(), one).unwrap_err().contains("yourself"));

    // In different folders the playlist goes to the one above.
    combine(&[alone, b.id], "Mix").unwrap();
    assert_eq!(lib.read("PS1/Mix.m3u"), b"Other/Alone.chd\nXeno/xeno_rus2.CUE\n");
    assert_eq!(scan_library(t.handle(), t.state()).await.unwrap().found, 3);
    assert_eq!(t.game("Mix.m3u").id, alone);
}

#[tokio::test(flavor = "multi_thread")]
async fn discs_put_together_by_hand_can_be_converted() {
    let (t, lib) = (TestApp::new(), TempDir::new());
    for d in ["zero_a", "zero_b"] {
        lib.put(&format!("Saturn/{d}.ccd"), "[Disc]\nSessions=1\n[Entry 0]\nPoint=0x01\nControl=0x00\nPLBA=0\n");
        lib.put(&format!("Saturn/{d}.img"), vec![5; 2352 * 3]);
    }
    scan(&t, &lib).await;
    let id = t.game("zero_a.ccd").id;
    combine_discs(t.state(), vec![id, t.game("zero_b.ccd").id], "Zero".into()).unwrap();
    let items = join_plan(t.state(), vec![id]).await.unwrap().items.into_iter().map(|i| JoinDisc { id, path: i.path }).collect::<Vec<_>>();
    assert_eq!(items.len(), 2);
    assert_eq!(join_tracks(t.handle(), t.state(), items, OldTracks::Keep).await.unwrap().problems, Vec::<String>::new());
    assert_eq!(lib.read("Saturn/Zero.m3u"), b"zero_a_mixed.cue\nzero_b_mixed.cue\n");
    assert_eq!(scan_library(t.handle(), t.state()).await.unwrap().found, 1);
    assert!(t.game("Zero.m3u").combined);
}

#[tokio::test(flavor = "multi_thread")]
async fn playstation_ccd_is_converted_before_it_is_sent() {
    let (t, lib, c) = (TestApp::new(), TempDir::new(), Console::start(Kind::TortOs));
    for d in ["Demo", "Epic (Disc 1)", "Epic (Disc 2)"] {
        lib.put(&format!("PS1/{d}/{d}.ccd"), "[Disc]\nSessions=1\n[Entry 0]\nPoint=0x01\nControl=0x00\nPLBA=0\n");
        lib.put(&format!("PS1/{d}/{d}.img"), vec![5; 2352 * 3]);
    }
    lib.put("PS1/Old/Old.cue", "FILE \"Old.img\" BINARY\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n");
    lib.put("PS1/Old/Old.img", vec![5; 2352]);
    lib.put("PS1/Old/Old.ccd", "[Disc]\n");
    let r = scan(&t, &lib).await;
    assert_eq!(r.found, 3, "{r:?}");
    connect(&t, &c, "Brick").await;
    let ids = [t.game("Demo.ccd").id, t.game("Epic.m3u").id];
    let sent = send_to_console(t.handle(), t.state(), vec![ids[0], ids[1], t.game("Old.cue").id]).await.unwrap();
    assert_eq!(sent.iter().map(|r| r.ok).collect::<Vec<_>>(), [false, false, true], "{:?}", sent.iter().map(|r| &r.error).collect::<Vec<_>>());
    assert!(sent[..2].iter().all(|r| r.error.as_ref().unwrap().contains("Convert it first")));
    assert_eq!(c.card.files(), ["roms/PlayStation/Old/Old.cue", "roms/PlayStation/Old/Old.img"]);

    let p = join_plan(t.state(), ids.to_vec()).await.unwrap();
    assert_eq!((p.items.len(), p.skipped.len()), (3, 0));
    let items = p.items.into_iter().map(|i| JoinDisc { id: i.id, path: i.path }).collect();
    let r = join_tracks(t.handle(), t.state(), items, OldTracks::Keep).await.unwrap();
    assert_eq!((r.done, r.problems), (3, vec![]));
    let sent = send_to_console(t.handle(), t.state(), ids.to_vec()).await.unwrap();
    assert!(sent.iter().all(|r| r.ok), "{:?}", sent.iter().map(|r| &r.error).collect::<Vec<_>>());
    let files = c.card.files();
    assert!(files.contains(&"roms/PlayStation/Demo_mixed/Demo_mixed.bin".to_string()) && !files.iter().any(|f| f.ends_with(".ccd")), "{files:?}");
}

fn only(r: &OnlyThere) -> Vec<(&str, &str)> {
    r.games.iter().map(|g| (g.system.as_str(), g.file_name.as_str())).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn downloads_games_that_are_only_on_the_console() {
    let mut picture = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(4, 4).write_to(&mut picture, image::ImageFormat::Png).unwrap();
    let picture = picture.into_inner();
    for kind in [Kind::TortOs, Kind::Companion] {
        let (t, lib, c) = (TestApp::new(), TempDir::new(), Console::start(kind));
        lib.put("roms/snes/Chrono (USA).sfc", "rom");
        lib.put("roms/snes/Metroid (USA).sfc", "rom");
        lib.put("roms/psx/Known/Known.cue", "FILE \"Track 1.bin\" BINARY\n");
        lib.put("roms/psx/Known/Track 1.bin", "x");
        scan(&t, &lib).await;
        let before = lib.files();

        c.put("roms/SNES/Chrono (USA).sfc", "rom");
        c.put("roms/SNES/Metroid (Japan).sfc", "other region");
        c.put("roms/SNES/F-Zero.sfc", "fast");
        c.put("roms/SNES/F-Zero.txt", "notes");
        c.put("roms/SNES/.media/F-Zero.png", &picture);
        c.put("roms/PlayStation/Known/Known.cue", "FILE \"Track 1.bin\" BINARY\n");
        c.put("roms/PlayStation/Known/Track 1.bin", "x");
        // Same track names as the game above, a playlist, and sheets in a folder below it.
        c.put("roms/PlayStation/Epic/Epic.m3u", "discs/Epic 1.cue\r\ndiscs/Epic 2.cue\r\n");
        for d in ["1", "2"] {
            c.put(&format!("roms/PlayStation/Epic/discs/Epic {d}.cue"), format!("FILE \"Track {d}.bin\" BINARY\n"));
            c.put(&format!("roms/PlayStation/Epic/discs/Track {d}.bin"), format!("disc {d}"));
        }
        c.put("roms/PlayStation/.media/Epic.png", &picture);
        // Discs without a playlist.
        for d in ["1", "2"] {
            c.put(&format!("roms/Saturn/Zero (Disc {d}).chd"), format!("zero {d}"));
        }
        c.put("roms/Saturn/Half.cue", "FILE \"Half.bin\" BINARY\n");
        c.put("roms/Ports/tool.sfc", "not a system");
        let there = c.card.files();
        let dev = connect(&t, &c, "Brick").await;

        let steps = std::sync::Arc::new(Mutex::new(Vec::new()));
        let heard = steps.clone();
        t.handle().listen_any("console-progress", move |e| heard.lock().unwrap().push(serde_json::from_str::<serde_json::Value>(e.payload()).unwrap()));
        let r = console_only(t.handle(), t.state()).await.unwrap();
        console_refresh(t.handle(), t.state()).await.unwrap();
        // They tell how far they are: from the start, never backwards, and up to the last one.
        let steps = steps.lock().unwrap().clone();
        for step in ["folders", "sheets"] {
            let steps: Vec<_> = steps.iter().filter(|s| s["step"] == step && s["total"] != 0).collect();
            let at = |k: &str| steps.iter().map(|s| s[k].as_u64().unwrap()).collect::<Vec<_>>();
            let (done, total) = (at("done"), at("total"));
            // The companion shows with its first system that it tells all of one at once: counting starts after that.
            let first = u64::from(kind == Kind::Companion && step == "folders");
            assert!(done.contains(&first) && done.iter().zip(&total).all(|(d, t)| d < t), "{steps:?}");
            assert_eq!(done.last().unwrap() + 1, *total.last().unwrap(), "{steps:?}");
        }
        assert_eq!(steps[0]["total"], 0, "how much there is to do is not known yet");
        assert_eq!(only(&r), [("PlayStation", "Epic.m3u"), ("SNES", "F-Zero.sfc"), ("SNES", "Metroid (Japan).sfc"), ("Saturn", "Half.cue"), ("Saturn", "Zero.m3u")], "{r:?}");
        let by = |n: &str| r.games.iter().find(|g| g.file_name == n).unwrap();
        assert_eq!((by("Epic.m3u").discs, by("Epic.m3u").files.len(), by("Zero.m3u").size), (2, 5, 12));
        assert_eq!(by("Metroid (Japan).sfc").like.as_deref(), Some("Metroid (USA).sfc"));
        assert_eq!(by("F-Zero.sfc").like, None);
        assert_eq!(by("Half.cue").lacks.as_deref(), Some("Saturn/Half.bin"));
        assert_eq!(r.places.len(), 2);
        assert_eq!(Path::new(&r.places["PlayStation"].path), lib.path().join("roms/psx"));
        assert_eq!((r.roots.len(), r.problems.len()), (1, 0));

        let root = lib.path().to_string_lossy().to_string();
        let want: Vec<String> = ["Epic.m3u", "F-Zero.sfc", "Zero.m3u"].iter().map(|n| by(n).path.clone()).collect();
        let covers = std::sync::Arc::new(Mutex::new(Vec::new()));
        let heard = covers.clone();
        t.handle().listen_any("cover-progress", move |e| heard.lock().unwrap().push(serde_json::from_str::<serde_json::Value>(e.payload()).unwrap()));
        let d = download_from_console(t.handle(), t.state(), want.clone(), root.clone()).await.unwrap();
        assert_eq!((d.downloaded, d.errors.len(), d.ids.len(), d.stopped), (3, 0, 3, false), "{d:?}");
        let covers: Vec<_> = covers.lock().unwrap().iter().map(|c| (c["done"].as_u64().unwrap(), c["total"].as_u64().unwrap())).collect();
        assert_eq!(covers, [(0, 3), (1, 3), (2, 3)]);
        let mut now = lib.files();
        now.retain(|f| !before.contains(f));
        assert_eq!(now, ["Saturn/Zero (Disc 1).chd", "Saturn/Zero (Disc 2).chd", "Saturn/Zero.m3u", "roms/psx/Epic/Epic.m3u",
            "roms/psx/Epic/discs/Epic 1.cue", "roms/psx/Epic/discs/Epic 2.cue", "roms/psx/Epic/discs/Track 1.bin", "roms/psx/Epic/discs/Track 2.bin", "roms/snes/F-Zero.sfc"]);
        assert_eq!(lib.read("roms/psx/Epic/discs/Track 2.bin"), b"disc 2");
        assert_eq!((c.card.files(), c.changes()), (there, 0), "nothing changes on the console");
        for n in ["Epic.m3u", "F-Zero.sfc", "Zero.m3u"] {
            assert_eq!(t.game(n).devices, [dev], "{n}");
        }
        assert_eq!(t.game("Zero.m3u").discs, 2);
        for n in ["Epic.m3u", "F-Zero.sfc"] {
            assert!(t.game(n).cover.is_some_and(|p| std::fs::read(p).unwrap() == picture), "{n}");
        }
        assert_eq!(only(&console_only(t.handle(), t.state()).await.unwrap()), [("SNES", "Metroid (Japan).sfc"), ("Saturn", "Half.cue")]);
        let old = download_from_console(t.handle(), t.state(), want, root).await;
        assert!(old.err().unwrap().contains("out of date"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_game_deleted_from_the_pc_comes_back_to_its_place() {
    let (t, lib, c) = (TestApp::new(), TempDir::new(), Console::start(Kind::TortOs));
    let file = lib.put("roms/snes/RPG/Chrono.sfc", "rom");
    lib.put("roms/snes/Other.sfc", "rom");
    scan(&t, &lib).await;
    let id = t.game("Chrono.sfc").id;
    update_game(t.state(), id, serde_json::from_str(r#"{"rating":5}"#).unwrap()).unwrap();
    std::fs::remove_file(&file).unwrap();
    c.put("roms/SNES/Chrono.sfc", "rom");
    connect(&t, &c, "Brick").await;
    // With and without a scan in between.
    for scanned in [false, true] {
        if scanned {
            std::fs::remove_file(&file).unwrap();
            scan(&t, &lib).await;
        }
        let r = console_only(t.handle(), t.state()).await.unwrap();
        assert_eq!(only(&r), [("SNES", "Chrono.sfc")]);
        let d = download_from_console(t.handle(), t.state(), vec!["SNES/Chrono.sfc".into()], lib.path().to_string_lossy().to_string()).await.unwrap();
        assert_eq!(d.ids, [id], "{d:?}");
        assert!(file.is_file());
        let g = t.game("Chrono.sfc");
        assert_eq!((g.rating, g.missing), (5, false));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_list_opens_without_a_new_look_at_the_console() {
    let (t, lib, c) = (TestApp::new(), TempDir::new(), Console::start(Kind::TortOs));
    let zelda = lib.put("snes/Zelda.sfc", "rom");
    scan(&t, &lib).await;
    for f in ["SNES/Zelda.sfc", "SNES/F-Zero.sfc", "SNES/Pilotwings.sfc"] {
        c.put(&format!("roms/{f}"), "rom");
    }
    c.put("roms/Saturn/Doom.cue", "FILE \"Doom.bin\" BINARY\n");
    c.put("roms/Saturn/Doom.bin", "1");
    connect(&t, &c, "Brick").await;
    let asked = || c.log.lock().unwrap().len();
    let names = |r: &OnlyThere| r.games.iter().map(|g| g.file_name.clone()).collect::<Vec<_>>();
    let open = || console_only(t.handle(), t.state());
    // Nothing is known yet, so it looks.
    assert_eq!(names(&open().await.unwrap()), ["F-Zero.sfc", "Pilotwings.sfc", "Doom.cue"]);
    let n = asked();
    assert_eq!(names(&open().await.unwrap()).len(), 3);
    assert_eq!(asked(), n, "from memory");

    // What changes on the PC counts at once: a download, and a game whose file is gone.
    let root = lib.path().to_string_lossy().to_string();
    let d = download_from_console(t.handle(), t.state(), vec!["SNES/F-Zero.sfc".into()], root).await.unwrap();
    assert_eq!(d.downloaded, 1, "{d:?}");
    std::fs::remove_file(zelda).unwrap();
    let n = asked();
    assert_eq!(names(&open().await.unwrap()), ["Pilotwings.sfc", "Zelda.sfc", "Doom.cue"]);
    assert_eq!(asked(), n);

    // What changes on the console does after a fresh look, or when the app changed it.
    c.put("roms/SNES/Aladdin.sfc", "rom");
    assert_eq!(open().await.unwrap().games.len(), 3);
    console_refresh(t.handle(), t.state()).await.unwrap();
    let n = asked();
    assert_eq!(open().await.unwrap().games.len(), 4);
    assert_eq!(asked(), n + 1, "the refresh has looked already; only the text of Doom.cue is read again");
    c.put("roms/SNES/Mario.sfc", "rom");
    remove_from_console(t.state(), vec![t.game("F-Zero.sfc").id]).await.unwrap();
    assert_eq!(open().await.unwrap().games.len(), 5);
    // And a file that is gone there shows when it fails.
    std::fs::remove_file(c.card.path().join("roms/SNES/Mario.sfc")).unwrap();
    let root = lib.path().to_string_lossy().to_string();
    assert_eq!(download_from_console(t.handle(), t.state(), vec!["SNES/Mario.sfc".into()], root).await.unwrap().errors.len(), 1);
    assert_eq!(open().await.unwrap().games.len(), 4);
}

/// The new companion tells all files of a system at once; TortOS and older companions are asked folder by folder.
#[tokio::test(flavor = "multi_thread")]
async fn a_whole_system_is_asked_for_at_once_where_it_can_be() {
    let mut seen = Vec::new();
    for (kind, requests) in [(Kind::Companion, 3), (Kind::OldCompanion, 8), (Kind::TortOs, 8)] {
        let (t, lib, c) = (TestApp::new(), TempDir::new(), Console::start(kind));
        lib.put("snes/Zelda.sfc", "rom");
        scan(&t, &lib).await;
        for f in ["SNES/Zelda.sfc", "SNES/F-Zero.sfc", "SNES/a/b/c/Deep.sfc", "SNES/a/b/c/d/Too deep.sfc", "Saturn/Doom/Doom.bin"] {
            c.put(&format!("roms/{f}"), "rom");
        }
        c.put("roms/Saturn/Doom/Doom.cue", "FILE \"Doom.bin\" BINARY\n");
        connect(&t, &c, "Brick").await;
        let before = c.log.lock().unwrap().len();
        assert_eq!(console_refresh(t.handle(), t.state()).await.unwrap().found, 1);
        let asked: Vec<String> = c.log.lock().unwrap()[before..].iter().filter(|l| l.contains(" roms")).cloned().collect();
        assert_eq!(asked.len(), requests, "{asked:?}");
        let r = console_only(t.handle(), t.state()).await.unwrap();
        seen.push(r.games.iter().map(|g| (g.path.clone(), g.size)).collect::<Vec<_>>());
    }
    assert_eq!(seen[0].iter().map(|g| g.0.as_str()).collect::<Vec<_>>(), ["SNES/a/b/c/Deep.sfc", "SNES/F-Zero.sfc", "Saturn/Doom/Doom.cue"]);
    assert_eq!((&seen[0], &seen[0]), (&seen[1], &seen[2]));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_last_list_is_there_at_the_next_connection() {
    let (t, lib, c) = (TestApp::new(), TempDir::new(), Console::start(Kind::Companion));
    lib.put("snes/Zelda.sfc", "rom");
    scan(&t, &lib).await;
    c.put("roms/SNES/F-Zero.sfc", "rom");
    c.put("roms/Saturn/Doom.cue", "FILE \"Doom.bin\" BINARY\n");
    c.put("roms/Saturn/Doom.bin", "1");
    connect(&t, &c, "Brick").await;
    let names = |r: &OnlyThere| r.games.iter().map(|g| g.file_name.clone()).collect::<Vec<_>>();
    assert!(console_only_saved(t.state()).await.unwrap().is_none());
    console_refresh(t.handle(), t.state()).await.unwrap();
    assert!(console_only_saved(t.state()).await.unwrap().is_none(), "the text of Doom.cue is not known yet");
    assert_eq!(names(&console_only(t.handle(), t.state()).await.unwrap()), ["F-Zero.sfc", "Doom.cue"]);

    // Connected again, and something is new there. The old list comes without a question to the console.
    connect(&t, &c, "Brick").await;
    c.put("roms/SNES/Aladdin.sfc", "rom");
    let n = c.log.lock().unwrap().len();
    let old = console_only_saved(t.state()).await.unwrap().unwrap();
    assert!(old.since.is_some());
    assert_eq!((names(&old), c.log.lock().unwrap().len()), (vec!["F-Zero.sfc".to_string(), "Doom.cue".to_string()], n));
    // The new look reads only sheets that changed.
    console_refresh(t.handle(), t.state()).await.unwrap();
    let now = console_only(t.handle(), t.state()).await.unwrap();
    assert_eq!((names(&now).len(), now.since), (3, None));
    assert!(!c.log.lock().unwrap()[n..].iter().any(|l| l.contains("Doom.cue")));

    // A deleted console leaves nothing for the next one with its number.
    let id = db::list_devices(&t.state().db.lock().unwrap()).unwrap().into_iter().find(|d| d.name == "Brick").unwrap().id;
    assert!(card_file(&t.state(), id).is_file());
    delete_device(t.state(), id).await.unwrap();
    assert!(!card_file(&t.state(), id).exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_chosen_for_new_systems_joins_the_library() {
    let (t, disk, c) = (TestApp::new(), TempDir::new(), Console::start(Kind::TortOs));
    // The library is one folder of the disk: a folder next to it, one inside it, and the one above it.
    disk.put("games/snes/Zelda.sfc", "rom");
    let path = |p: &str| disk.path().join(p).to_string_lossy().to_string();
    add_root(t.state(), path("games")).unwrap();
    scan_library(t.handle(), t.state()).await.unwrap();
    for d in ["new", "games/more"] {
        std::fs::create_dir(path(d)).unwrap();
    }
    for f in ["SNES/F-Zero.sfc", "Game Boy/Tetris.gb", "Game Boy Advance/Fusion.gba", "Genesis/Sonic.md"] {
        c.put(&format!("roms/{f}"), "rom");
    }
    connect(&t, &c, "Brick").await;
    let roots = || db::list_roots(&t.state().db.lock().unwrap()).unwrap();
    for (game, to, at, want) in [
        // Its system has a folder, so nothing goes into the chosen one.
        ("SNES/F-Zero.sfc", "new", "games/snes/F-Zero.sfc", vec!["games"]),
        ("Game Boy/Tetris.gb", "games/more", "games/more/Game Boy/Tetris.gb", vec!["games"]),
        ("Game Boy Advance/Fusion.gba", "new", "new/Game Boy Advance/Fusion.gba", vec!["games", "new"]),
        ("Genesis/Sonic.md", "", "Genesis/Sonic.md", vec!["", "games", "new"]),
    ] {
        console_only(t.handle(), t.state()).await.unwrap();
        let root = if to.is_empty() { disk.path().to_string_lossy().to_string() } else { path(to) };
        let d = download_from_console(t.handle(), t.state(), vec![game.into()], root).await.unwrap();
        assert_eq!((d.downloaded, d.ids.len(), d.errors.len()), (1, 1, 0), "{game}: {d:?}");
        assert!(disk.path().join(at).is_file(), "{at}: {:?}", disk.files());
        let want: Vec<PathBuf> = want.iter().map(|w| if w.is_empty() { disk.path().to_path_buf() } else { disk.path().join(w) }).collect();
        assert_eq!(roots().iter().map(PathBuf::from).collect::<Vec<_>>(), want, "{game}");
    }
    // One library folder inside another: every game is there once.
    let n = db::list_games(&t.state().db.lock().unwrap()).unwrap().len();
    assert_eq!(n, 5);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_download_leaves_nothing_behind() {
    let (t, lib, c) = (TestApp::new(), TempDir::new(), Console::start(Kind::TortOs));
    lib.put("snes/Zelda (USA).sfc", "rom");
    scan(&t, &lib).await;
    c.put("roms/PlayStation/Epic/Epic.cue", "FILE \"Epic 1.bin\" BINARY\nFILE \"Epic 2.bin\" BINARY\n");
    c.put("roms/PlayStation/Epic/Epic 1.bin", "1");
    c.put("roms/PlayStation/Epic/Epic 2.bin", "2");
    c.put("roms/SNES/Aladdin.sfc", "from the console");
    connect(&t, &c, "Brick").await;
    let root = lib.path().to_string_lossy().to_string();
    let all = || vec!["PlayStation/Epic/Epic.cue".to_string(), "SNES/Aladdin.sfc".to_string()];
    console_only(t.handle(), t.state()).await.unwrap();

    // A file that appeared since is not written over, and the other game still comes.
    std::fs::remove_file(c.card.path().join("roms/PlayStation/Epic/Epic 2.bin")).unwrap();
    lib.put("snes/Aladdin.sfc", "mine");
    let before = lib.files();
    let d = download_from_console(t.handle(), t.state(), all(), root.clone()).await.unwrap();
    assert_eq!((d.downloaded, d.errors.len()), (0, 2), "{d:?}");
    assert!(d.errors[0].contains("not found") && d.errors[1].contains("another file with this name"), "{d:?}");
    assert_eq!(lib.files(), before);
    assert!(!lib.path().join("PlayStation").exists());
    assert_eq!(lib.read("snes/Aladdin.sfc"), b"mine");

    // The console goes away: one clear reason, not one for every game.
    c.reopened.store(true, Ordering::Relaxed);
    let d = download_from_console(t.handle(), t.state(), all(), root.clone()).await.unwrap();
    assert_eq!(d.errors.len(), 2);
    assert!(d.errors[1].contains("1 more not downloaded: the console has a new PIN"), "{d:?}");
    assert!(download_from_console(t.handle(), t.state(), all(), "elsewhere".into()).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn connects_by_the_cable_or_by_wifi() {
    let (t, usb, wifi) = (TestApp::new(), Console::start(Kind::TortOs), Console::start(Kind::TortOs));
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    let go = |wifi: &str, usb: &str, pin: &str| console_connect(t.state(), 0, "RG".into(), wifi.into(), usb.into(), pin.into());
    let at = |c: &Console| format!("http://{}", c.host);

    let both = go(&wifi.host, &usb.host, PIN).await.unwrap();
    assert_eq!(both.base, at(&usb), "the cable is faster");
    assert_eq!((both.device.host.as_str(), both.device.usb_host.as_str()), (wifi.host.as_str(), usb.host.as_str()), "both are kept");
    assert_eq!(go(&wifi.host, &closed, PIN).await.unwrap().base, at(&wifi));
    assert_eq!(go(&closed, &usb.host, PIN).await.unwrap().base, at(&usb));
    assert_eq!(go("", &usb.host, PIN).await.unwrap().base, at(&usb));
    assert_eq!(go(&wifi.host, "", PIN).await.unwrap().base, at(&wifi));
    assert_eq!(go(&wifi.host, &closed, "0000").await.err().unwrap(), "Wrong PIN");
    let none = go(&closed, &closed.replace("127.0.0.1", "localhost"), PIN).await.err().unwrap();
    assert!(none.starts_with("Cannot reach") && none.lines().count() == 2, "{none}");
}

#[tokio::test(flavor = "multi_thread")]
async fn marks_of_two_systems_on_one_handheld_stay_apart() {
    let (t, _lib, id) = gba_app().await;
    let (tortos, android) = (Console::start(Kind::TortOs), Console::start(Kind::Companion));
    let brick = connect(&t, &tortos, "ARC").await;
    // The handheld was started with Android instead: the same address, another system.
    let go = |device: i64| console_connect(t.state(), device, "".into(), android.host.clone(), String::new(), PIN.into());
    let refused = go(brick).await.err().unwrap();
    assert!(refused.contains("\"ARC\" is TortOS, but Android"), "{refused}");
    assert_eq!(db::get_device(&t.state().db.lock().unwrap(), brick).unwrap().host, tortos.host, "nothing is changed");

    let duo = go(0).await.unwrap().device;
    assert_eq!((duo.name.as_str(), duo.os.as_str()), ("Android", "android"));
    android.put("roms/Game Boy Advance/Quest (USA).gba", "x");
    assert_eq!(go(brick).await.unwrap().device.id, duo.id, "the entry of what answers there");
    console_refresh(t.handle(), t.state()).await.unwrap();
    assert_eq!(t.game("Quest (USA).gba").devices, [duo.id]);
    assert_eq!(t.game("Quest (USA).gba").id, id);
}

#[tokio::test(flavor = "multi_thread")]
async fn knows_how_much_room_there_is() {
    let space = |t: &TestApp, id: i64| db::get_device(&t.state().db.lock().unwrap(), id).unwrap().space;
    let used = |folder: &str, volume: usize, bytes: u64| space::Used { volume, folder: folder.into(), bytes };
    let (t, lib, c) = (TestApp::new(), TempDir::new(), Console::start(Kind::Companion));
    lib.put("snes/Chrono.sfc", [1; 300]);
    lib.put("psx/Epic.cue", "FILE \"Epic.bin\" BINARY\n");
    lib.put("psx/Epic.bin", [2; 1000]);
    scan(&t, &lib).await;
    let ids = vec![t.game("Chrono.sfc").id, t.game("Epic.cue").id];
    let tell = |sd: u64| c.put("space.json", format!(r#"{{"volumes":[{{"name":"SD card","free":{sd},"total":9000}},{{"name":"Internal storage","free":70,"total":100}}]}}"#));
    tell(5000);
    c.put("roms/SNES/Zelda.sfc", [3; 40]);
    let dev = connect(&t, &c, "Duo").await;
    assert_eq!(space(&t, dev).unwrap().volumes[0], space::Volume { name: "SD card".into(), free: 5000, total: 9000 });
    console_refresh(t.handle(), t.state()).await.unwrap();
    assert_eq!(space(&t, dev).unwrap().used, [used("SNES", 0, 40)]);

    // The tracks count, not only the sheet. What is there already takes nothing.
    assert_eq!(send_size(t.state(), ids.clone()).await.unwrap(), 300 + 1000 + 23);
    assert!(send_to_console(t.handle(), t.state(), vec![ids[0]]).await.unwrap()[0].ok);
    assert_eq!(send_size(t.state(), ids).await.unwrap(), 1023);
    tell(4000);
    // Connecting again keeps what the games take up; what was typed in Setup does not touch it.
    connect(&t, &c, "Duo").await;
    let mut d = db::get_device(&t.state().db.lock().unwrap(), dev).unwrap();
    d.space = None;
    let d = save_device(t.state(), d).unwrap();
    let s = d.space.unwrap();
    assert_eq!((s.volumes[0].free, s.used), (4000, vec![used("SNES", 0, 40)]));

    // TortOS says only what is free, and only over the cable.
    let brick = Console::start(Kind::TortOs);
    let id = connect(&t, &brick, "Brick").await;
    assert_eq!(space(&t, id), None);
    brick.put("update.json", r#"{"name":"TortOS","room":12345}"#);
    connect(&t, &brick, "Brick").await;
    assert_eq!(space(&t, id).unwrap().volumes, [space::Volume { name: "Card".into(), free: 12345, total: 0 }]);
    brick.put("update.json", r#"{"name":"TortOS","room":-1}"#);
    connect(&t, &brick, "Brick").await;
    assert_eq!(space(&t, id).unwrap().volumes[0].free, 12345, "the card could not say: what was known stays");
}
