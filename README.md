# Retro Library

An app for Windows and macOS (beta) for a retro game collection: covers, tags, ratings and play statuses, plus sending games
to your handheld over Wi-Fi or USB and backing up its saves. One portable program, no installer, no account.

![The library with covers, statuses and consoles](docs/library.jpg)

- **Finds your games** in the folders you point it at, and gets covers and info from libretro.
- **Keeps track** of what you are playing, what you finished, and which console each game is on.
- **Sends games** and their covers to a handheld with [TortOS](https://tortos.games/) or
  [plorpOS](https://github.com/thwonp/plorpOS) through its built-in "Over The Hare" server, and imports play time from it.
  TortOS also works over a USB cable ("Down To The Wire").
- **Backs up saves** and save states to the PC, restores them, and moves saves between consoles.
- **Android handhelds** work too, over Wi-Fi, with a small companion app (RetroArch, Azahar, PPSSPP and DraStic saves).

It does not come with games and does not download them: it works with the files you already have.

## Download

Get `RetroLibrary-win64.zip` from the [latest release](../../releases/latest), unpack it to any folder and run
`RetroLibrary.exe`. Works on 64-bit Windows 10 and 11.

The program is not signed, so Windows SmartScreen may warn about it on the first start: **More info → Run anyway**.
You can also [build it yourself](#building).

**Mac (beta):** get the `.dmg` from the [releases page](../../releases), open it and drag Retro Library to Applications.
One file for Apple silicon and Intel, macOS 13 or newer. The app is not notarized by Apple, so macOS blocks the first start:
press **Done**, then **System Settings → Privacy & Security → Open Anyway**. If it only says that the application can't be opened,
run `xattr -dr com.apple.quarantine "/Applications/Retro Library.app"` in Terminal and start it again. When it asks to find devices on the local network,
allow it: without that it cannot reach a handheld.

For an Android handheld, install `RetroLibraryCompanion.apk` from the same release on the handheld.

## Quick start

1. **⚙ Setup**: add your ROM folders, with one subfolder per system (`snes`, `Mega Drive`, `psx`, `gba`…).
2. **Scan**, then **Scrape** to get covers and info.
3. To connect a handheld, open **MENU > Over The Hare** on it (**MENU > Down To The Wire** on the USB cable;
   on plorpOS, **MENU > Network Services > Over The Hare**), or start the companion app. Then
   press **Console sync** and type the address and the PIN from its screen. There is a field for the Wi-Fi address and one for the
   USB cable; both are remembered, and the app connects by the one that answers.

<img src="docs/console.jpg" width="420" alt="The console window: refresh games, import play stats, back up saves">

This is the first public version, made for TortOS on Anbernic handhelds and for a Retroid with Android; other devices
should work but have not been tried. [Bug reports](../../issues/new/choose) are welcome: press **⚙ Setup → Report a problem** and
drag the saved `retro-library-report.log` into the form. Your user name and network addresses are taken out of it, but game
titles and folder names stay, so look through it first.

## Features in detail

- **Several ROM folders** (⚙ Setup). All are scanned together; if a drive
  is disconnected, its games stay in the library untouched.
- **Scanning.** The system is detected from the folder name
  (`snes`, `Mega Drive`, `psx`, `gba`, `Game Boy Advance`…) or from a unique
  extension. `.bin` alone can be Genesis or Atari 2600, so such games need a folder of their system; it can also be above the folder you add (`Mega Drive/new`). `.bin` files behind a `.cue`/`.gdi` are hidden, only the `.cue` stays in the library.
  Games that disappear from the disk are marked, not deleted (ratings and tags are kept).
- **Games on several discs.** Discs whose names differ only by "(Disc 1)", "(CD2)", "disc 1" and the like become one game:
  the scan writes an `.m3u` playlist next to them (or next to their folders, if every disc has its own). Rating, tags, notes,
  play time and save backups of the separate discs go to that game. Saves and save states made with a separate disc
  are put on the console under the name of the whole game. Sets with a disc missing stay as they are. The app keeps its own playlists
  up to date and never changes one that you made or edited. A disc icon on the cover shows the number of discs.
  If the names do not tell ("game.cue", "game2.cue"), select the discs, right-click, "Combine into one game…". "Split into separate discs…" undoes it.
- **Statuses:** Not played, Wishlist, Playing, Beaten, Completed 100%, Dropped.
- **Rating** of 1–5 stars, **tags**, notes, manual title and system edits.
- **Covers:** picked up automatically from `.media/`, `Imgs/`, `images/`,
  `boxart/`, `covers/` next to the ROM (by file name), or chosen by hand.
- **Consoles.** A list of your consoles (⚙ Setup): with TortOS or any other.
  A handheld that starts both TortOS and Android gets an entry for each; the app sees which one answers and uses the right entry.
  Each game is marked with the consoles it is installed on; the sidebar filters
  by "what can I play where" and "not installed anywhere". Marks can be set
  for several selected games at once.
- **TortOS console:**
  - connect with the address and PIN from the Over The Hare screen;
  - send one or several games (Ctrl/Shift+click) to `Roms/<system>/` with progress, and the game is marked as installed on that
    console right away; for `.cue`/`.gdi`/`.m3u` all tracks/discs are sent too, for `.ccd` its `.img` and `.sub`, for `.mds` its
    `.mdf`; if one of them is missing, the game is not sent and the app says which file it needs;
    PlayStation `.ccd` images have to be converted first (see below), because the console does not read them;
  - a game with several files (`.m3u`, `.cue`, `.ccd`, `.gdi`) gets a folder of its own there, `Roms/<system>/<name>/`, which TortOS
    shows as one game; if the game is on the console already, it stays where it is;
  - the cover goes to `Roms/<system>/.media/<name>.png` (jpg/webp are converted to png);
  - "Refresh the list of games on this console" (checks the marks against what is really on the card);
  - room: a strip under each console in the sidebar shows how much is free, also from the last connection; selecting several games
    tells what will be left; the console window shows what each system takes up. The Android companion (0.5.16 and newer) tells
    all of it. TortOS tells only what is free, and only over the USB cable;
  - "Games only on this console…" lists the games there that this PC does not have, and downloads the chosen ones into the library:
    to the folder where the games of that system are, or to a new one in any folder you choose, with all discs and tracks and the cover. A game that looks like
    one in the library (another region or version) is not ticked. A game deleted from the PC comes back to its old place with its
    rating and tags. Files on the PC are never written over, and nothing changes on the console. The app tells after connecting how
    many there are. This works with Android handhelds too;
  - stats import: downloads `library.db` from the console and extracts sessions
    (play time, number of launches, last launch).

- **Scraping** (the "🔎 Scrape" button or "Find cover and info" in the game panel):
  covers from [libretro-thumbnails](https://github.com/libretro-thumbnails) with the same
  matching rules as TortOS (system catalog, exact name, then
  normalized title with the region considered); genre, year, developer, publisher
  and number of players from [libretro-database](https://github.com/libretro/libretro-database)
  `metadat/`. PlayStation also has descriptions. No keys or accounts needed.
  Catalogs are cached for a week in `RetroLibraryData/scrape-cache`.

- **Manuals** (the book button in the game panel, or "Download manual" on the right-click menu for one or many games):
  game manuals in PDF from [ScreenScraper](https://www.screenscraper.fr). A game is found by its file name, size and, for files up to
  64 MB, CRC32; the manual of the region in the file name is preferred, then USA, World, Europe. It is saved as
  `manuals/<file name>.pdf` next to the ROM (in `RetroLibraryData/manuals/<system>/` if that folder cannot be written), and
  "Open manual" shows it in the system's PDF viewer. Manuals already in `manuals/` or next to the ROM are picked up by the scan.
  "Search manual online" looks the game up on archive.org for what ScreenScraper does not have.
  This needs a ScreenScraper developer id and password (⚙ Setup → Manuals); a personal ScreenScraper login is optional
  and raises the daily quota. They are kept in `RetroLibraryData/screenscraper.json`, never in the repository.

- **Walkthroughs** (the route button in the game panel, or "Walkthrough" on the right-click menu): opens the game's page on
  [StrategyWiki](https://strategywiki.org) in the browser, or a search there if no page has the game's title; GameFAQs and archive.org
  are searched by title. Your own PDF or TXT file can be attached to a game to read offline: it is copied to
  `walkthroughs/<file name>.pdf` or `.txt` next to the ROM (or to `RetroLibraryData/walkthroughs/<system>/`). Files put there by hand are
  picked up by the scan. Removing one moves the copy to the Recycle Bin.

- **Open console** (top bar) opens the page of the connected TortOS console, Over The Hare or Down To The Wire, in a window
  of the app without asking for the PIN again. With no console connected it looks for one on the USB cable, then at the saved
  addresses, and opens its page in the browser, which asks for the PIN; if several are found, it asks which. The page has to be
  open on the console. USB works on Windows 11 and has been used on Windows 10 too, though TortOS warns that Windows 10 may have no driver for it.

- **Connection.** While a console is connected the app asks every 10 seconds whether it is still there. If it went offline,
  or Over The Hare was opened again with a new PIN, the button says so instead of staying green.
- **Disc images in one file.** Some emulators read only discs with all tracks in one `.bin`. "Convert disc to _mixed"
  (right-click on games, or ⚙ Setup for the whole library) makes `Game_mixed.cue` and `Game_mixed.bin` from a `.cue` with a file
  per track, or from a CloneCD image (`.ccd`, `.img`, `.sub`). The old files stay, move to a `.original` subfolder, or go to the
  Recycle Bin (the Trash on a Mac) once every byte of the tracks was found in the new file; this also works for discs converted earlier. Of a `.sub`
  only the pauses between tracks get into the `.cue`; a few copy-protected PlayStation games need the rest of it. The app also
  corrects the track marks in `_mixed.cue` files made by Multibin2bin, which loses the hour past 60 minutes; the old sheet is
  kept as `.cue.old`, and goes to the Recycle Bin along with the tracks if you choose to delete them.
- **Saves** (the Saves section in the game panel and "💾 Back up all saves" in the console window):
  battery saves from `Saves/<system>/` and save states from `.tortos/<system>/` are copied
  to `RetroLibraryData/save-backups/<system>/<rom>/<date-time>/` with the same paths as on the console.
  A new copy is made only if something has changed; the list says what, and files that did not change are hard links to
  the copy before, so they take no more space. A game that is in the library twice has one set of copies. Restoring puts the files back,
  after saving what is on the console at that moment. Saves of games that are not in the library
  go to `save-backups/_other/` during a full backup.

- **Nintendo 3DS (Azahar):** works with Azahar and its forks on an Android handheld with the companion app 0.3.0 or newer.
  Azahar keeps saves by title id, so the id is read from the file (`.cia`, `.cci`, `.3ds`, `.cxi` and the compressed `.z*`),
  and saves are found whatever the file is called. A save can be backed up, put back or moved to another handheld with Azahar;
  save states load only in the same Azahar version. Close Azahar before putting saves on the console.
  A `.cia` has to be installed in Azahar after sending. Encrypted files are marked: Azahar cannot open them.

- **PSP (PPSSPP):** the same with PPSSPP and the companion app 0.4.0 or newer. Saves go by the disc id, read from the `.iso` or `.cso`
  (not from a `.chd`, so the saves of those are not found). Save states come with their pictures.
  `EBOOT.PBP` files are not scanned: most are PS1 games, which PPSSPP cannot run.
  Covers and info of PSP and 3DS games are found by the serial inside the file, so file names do not matter; the name is the fallback.
- **Atari 2600:** `.a26`, `.bin` and `.zip` in a folder such as `atari2600`. TortOS has no such system;
  on an Android handheld it needs a companion app newer than 0.5.9.
- **ScummVM:** a game is a folder here, not a file. Put the folders of the games into one called `ScummVM` (or `ScummVMgames`);
  each becomes one game in the library and is sent, downloaded and deleted as a whole. A folder with only an installer or a disc image
  is left out. "Scrape" also gives a game its full name if the title was not changed ("indy4cd" becomes "Indiana Jones and the Fate of Atlantis").
  It needs an Android handheld with a companion app newer than 0.5.13. ScummVM keeps its list of games in its own memory:
  add each new game there once (Add Game).
  Its saves are in its own memory too, until you give it another place: make a folder `ScummVMsaves` next to the folder of the games and choose it
  in ScummVM under Global Options, Paths, Save Path. From then on they are backed up and put back like all others (companion newer than 0.5.14).
  Saves made before that do not move by themselves.

## Where the data lives

Next to the exe in `RetroLibraryData/` (`library.db`, `covers/` and the ScreenScraper keys in `screenscraper.json`). If that place
is not writable (for example, the exe is in Program Files), in `%APPDATA%\app.retrolibrary.desktop`.

On a Mac always in `~/Library/Application Support/app.retrolibrary.desktop`, so a new version of the app does not touch it.

## Building

You need [Rust](https://rustup.rs) and Node.js 22+. Windows needs WebView2 (Windows 10/11 already has it).

```
npm install
npm run dev        # run in development mode
npm run build      # src-tauri/target/release/retro-library(.exe)
npm run typecheck  # check the interface code without building
```

`npm run build` type-checks and bundles the interface into `ui/dist` first (Vite) and stops on a type error.

Only one window opens per library: a second start shows the one that is already running.
`RETROLIBRARY_DATA_DIR` (a full path) makes the app use another data folder.

The releases are built on GitHub (`.github/workflows/build.yml`): a push to the branch `release` makes a draft release with the `.zip`,
the `.dmg`, the companion's `.apk` and the files for the update inside the apps. Publishing the draft makes the tag. A push to `main`
and a run started by hand build all three too and keep them with the run. On a Mac: `npx tauri build --bundles dmg`.

## Updates

The app asks `releases/latest` on GitHub for `latest.json` (written by `tools/latest.py`) at every start, unless that is switched off
in Setup. A newer version is installed only after a click, and only if `latest.json` is signed with the key that belongs to
`src-tauri/update-key.pub` (Ed25519, the private half is the repository secret `UPDATE_KEY`). On Windows the version before stays
next to the new one as `RetroLibrary.old.exe`. The companion looks there too, when it is opened; Android checks its signature.

To try an update, put a folder `latest/download/` with a signed `latest.json` and a folder `download/v<version>/` with the files behind
any web server and start the app with `RETROLIBRARY_UPDATE_URL` set to its address.

## Tests

```
npm test                # type check, interface tests, Rust tests
npm run test:ui         # interface only (Vitest, jsdom)
npm run test:rust       # backend only
npm run test:companion  # Android companion; needs Gradle and the Android SDK
```

They use no network, no console and never a real library: Rust tests work in temporary folders
with a small console server of their own (`src-tauri/src/testing.rs`, scenarios in `e2e.rs`),
interface tests run the real page against a made-up backend (`ui/test/app.ts`), and companion
tests use a temporary folder as the handheld. Two more Rust tests need the internet or a running
mock server and are skipped unless asked for (`cargo test -- --ignored`).

To try the built app by hand, set `RETROLIBRARY_DATA_DIR` to a copy of the library.

Without a console, sending can be tried against a mock server:

```
python tools/mock_hare.py 8099 mock-sdcard   # PIN 1234
```

and connect to `127.0.0.1:8099` in the app.

## How it is organized

- `src-tauri/src/systems.rs` — TortOS systems (folders, tags, extensions) and folder aliases
- `src-tauri/src/scan.rs` — disk scanning
- `src-tauri/src/db.rs` — SQLite: games, tags, settings, sessions
- `src-tauri/src/saves.rs`, `transfer.rs` — save backups and moving them between consoles
- `src-tauri/src/instance.rs` — data folder and the one-app-per-library lock
- `src-tauri/src/hare.rs` — Over The Hare client (`/api/auth`, `list`, `file`, `mkdir`)
- `src-tauri/src/space.rs` — room on the consoles and what takes it up
- `src-tauri/src/pull.rs` — games that are only on the console, and where they go on the PC
- `src-tauri/src/nearby.rs` — finding the page of a console on the USB cable or Wi-Fi
- `src-tauri/src/page_window.rs` — the window with the connected console's page
- `src-tauri/src/titles.rs` — title id and encryption of Nintendo 3DS files
- `src-tauri/src/scummvm.rs` — ScummVM games: folders instead of files
- `src-tauri/src/psp.rs` — disc id of PSP images
- `src-tauri/src/playlists.rs` — finding the discs of one game or combining chosen ones, and the app's own `.m3u` playlists
- `src-tauri/src/discs.rs` — joining the tracks of disc images
- `src-tauri/src/ccd.rs` — a .cue for CloneCD images
- `src-tauri/src/recycle.rs` — the Windows Recycle Bin and the Trash of a Mac
- `src-tauri/src/applog.rs` — the log in `RetroLibraryData/logs` (three files of 1 MB; ⚙ Setup → Show log file)
- `src-tauri/src/report.rs` — the copy of the log for bug reports, without names and addresses
- `src-tauri/src/stats.rs` — reads sessions from the TortOS `library.db`
- `src-tauri/src/scrape.rs` — libretro scraping (a port of the TortOS `artscrape.c` rules)
- `src-tauri/src/manuals.rs` — game manuals from ScreenScraper
- `src-tauri/src/walkthroughs.rs` — the game's page on StrategyWiki and the user's own walkthrough files
- `ui/index.html`, `ui/style.css`, `ui/fonts/` — page, styles, fonts
- `ui/src/` — interface code in TypeScript, no framework. `api.ts` lists every Rust command and
  event with its types, `types.ts` mirrors the Rust structs, `state.ts` holds the app state,
  `render.ts` redraws from it; the rest is one file per part of the window

## Credits

- [TortOS](https://tortos.games/) by Eric Reinsmidt and its fork [plorpOS](https://github.com/thwonp/plorpOS) by Thwonp:
  the server this app talks to, and the cover matching rules in `scrape.rs` (MIT)
- [libretro-thumbnails](https://github.com/libretro-thumbnails) and [libretro-database](https://github.com/libretro/libretro-database):
  covers and game info
- [ScreenScraper](https://www.screenscraper.fr): game manuals
- [Tauri](https://tauri.app); fonts [Chakra Petch](https://fonts.google.com/specimen/Chakra+Petch) and
  [Russo One](https://fonts.google.com/specimen/Russo+One) (SIL Open Font License)

Game titles, covers and trademarks belong to their owners. This project is not affiliated with them.

## License

[GPL-3.0](LICENSE), copyright (c) 2026 Serge S. Licenses of the bundled libraries are in `THIRD-PARTY-LICENSES.txt` in the release.
