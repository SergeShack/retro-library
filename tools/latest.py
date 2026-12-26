"""Writes latest.json, which tells the installed apps about a release (src-tauri/src/updates.rs, Updates.kt).

python tools/latest.py <folder with the release files> [--key key.pem]

With a key it also signs it as latest.json.sig and checks that the apps will accept the signature.
"""
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FILES = {
    "windows": "RetroLibrary-win64.zip",
    "macos": "RetroLibrary-macos.app.tar.gz",
    "android": "RetroLibraryCompanion.apk",
}


def main(folder, key=None):
    folder = Path(folder)
    files = {}
    for system, name in FILES.items():
        data = (folder / name).read_bytes()
        files[system] = {"name": name, "size": len(data), "sha256": hashlib.sha256(data).hexdigest()}
    # The companion has version numbers of its own.
    gradle = (ROOT / "android" / "app" / "build.gradle.kts").read_text()
    files["android"]["version"] = re.search(r'versionName = "(.+)"', gradle)[1]
    files["android"]["code"] = int(re.search(r"versionCode = (\d+)", gradle)[1])
    shown = (ROOT / "android/app/src/main/java/app/retrolibrary/companion/HareServer.kt").read_text()
    if f'VERSION = "{files["android"]["version"]}"' not in shown:
        sys.exit("The companion shows another version (HareServer.kt) than it has (build.gradle.kts)")
    version = json.loads((ROOT / "package.json").read_text())["version"]
    out = folder / "latest.json"
    out.write_text(json.dumps({"version": version, "files": files}, indent=2) + "\n")
    if key:
        sig = folder / "latest.json.sig"
        subprocess.run(["openssl", "pkeyutl", "-sign", "-rawin", "-inkey", key, "-in", out, "-out", sig], check=True)
        subprocess.run(["openssl", "pkeyutl", "-verify", "-rawin", "-pubin", "-inkey", ROOT / "src-tauri" / "update-key.pub",
                        "-in", out, "-sigfile", sig], check=True)
    print(out.read_text())


if __name__ == "__main__":
    args = sys.argv[1:]
    main(args[0], args[2] if args[1:2] == ["--key"] else None)
