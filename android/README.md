# Retro Library Companion (Android)

A small Android app for handhelds like the Retroid Pocket. It runs a server that speaks the same
API as TortOS "Over The Hare", so Retro Library connects to it like to a TortOS console
(Console → TortOS / Android companion, address and PIN from the app's screen).

- `roms/<System>` maps to the existing ROM folder (`ROMs/snes`, `ROMs/psx`, …).
- `saves/<System>` and `states/<System>` show RetroArch saves and states of that system's ROMs.
- `saves/3DS/<title id>/...` and `states/3DS/<title id>.<slot>.cst` show the saves and states of Azahar
  (any build, also Citra and its forks), found by the folder that has `sdmc` inside.
- `saves/PSP/<disc id>.../...` and `states/PSP/<disc id>_<version>_<slot>.ppst|jpg` show those of PPSSPP.
- `/api/space` tells how much room there is on the SD card and inside, the storage for new games first.
- `/api/apps` lists installed Android games for import into the library.

Build: `gradle assembleRelease` (needs the Android SDK; `ANDROID_HOME` or `local.properties`).
The APK lands in `app/build/outputs/apk/release/`, signed with `~/.android/debug.keystore`. GitHub builds the released one with the keystore
from the repository secret `ANDROID_KEYSTORE` (the file in base64), because an update only installs over a version with the same key.
