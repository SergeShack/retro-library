# Retro Library

A desktop app for a retro game library: tags, ratings, statuses, covers
and sending games to a [TortOS](https://github.com/thwonp/TortOS) console through its
built-in "Over The Hare" server. Made with Tauri 2 (Rust + HTML/JS), builds
into a single portable `.exe`.

## Features (prototype)

- **ROM folder scanning.** The system is detected from the folder name
  (`snes`, `Mega Drive`, `psx`, `gba`, `Game Boy Advance`…) or from a unique
  extension. `.bin` files behind a `.cue`/`.gdi` are hidden, only the `.cue` stays in the library.
  Games that disappear from the disk are marked, not deleted (ratings and tags are kept).
- **Statuses:** Not played, Wishlist, Playing, Beaten, Completed 100%, Dropped.
- **Rating** of 1–5 stars, **tags**, notes, manual title and system edits.
- **Covers:** picked up automatically from `.media/`, `Imgs/`, `images/`,
  `boxart/`, `covers/` next to the ROM (by file name), or chosen by hand.
- **TortOS console:**
  - connect with the address and PIN from the Over The Hare screen;
  - send one or several games (Ctrl/Shift+click) to `Roms/<system>/`
    with progress; for `.cue`/`.gdi`/`.m3u` all tracks/discs are sent too;
  - the cover goes to `Roms/<system>/.media/<name>.png` (jpg/webp are converted to png);
  - "Mark games already on the console";
  - stats import: downloads `library.db` from the console and extracts sessions
    (play time, number of launches, last launch).

- **Scraping** (the "🔎 Scrape" button or "Find cover and info" in the game panel):
  covers from [libretro-thumbnails](https://github.com/libretro-thumbnails) with the same
  matching rules as TortOS (system catalog, exact name, then
  normalized title with the region considered); genre, year, developer, publisher
  and number of players from [libretro-database](https://github.com/libretro/libretro-database)
  `metadat/`. PlayStation also has descriptions. No keys or accounts needed.
  Catalogs are cached for a week in `RetroLibraryData/scrape-cache`.

## Where the data lives

Next to the exe in `RetroLibraryData/` (`library.db` and `covers/`). If that place
is not writable (for example, the exe is in Program Files), in `%APPDATA%\app.retrolibrary.desktop`.

## Building

You need [Rust](https://rustup.rs) and Node.js 18+. Windows needs WebView2 (Windows 10/11 already has it).

```
npm install
npm run dev        # run in development mode
npm run build      # src-tauri/target/release/retro-library.exe
```

Tests: `cd src-tauri && cargo test`.

Without a console, sending can be tried against a mock server:

```
python tools/mock_hare.py 8099 mock-sdcard   # PIN 1234
```

and connect to `127.0.0.1:8099` in the app.

## How it is organized

- `src-tauri/src/systems.rs` — TortOS systems (folders, tags, extensions) and folder aliases
- `src-tauri/src/scan.rs` — disk scanning
- `src-tauri/src/db.rs` — SQLite: games, tags, settings, sessions
- `src-tauri/src/hare.rs` — Over The Hare client (`/api/auth`, `list`, `file`, `mkdir`)
- `src-tauri/src/stats.rs` — reads sessions from the TortOS `library.db`
- `src-tauri/src/scrape.rs` — libretro scraping (a port of the TortOS `artscrape.c` rules)
- `ui/` — interface (plain HTML/CSS/JS, no bundler)
