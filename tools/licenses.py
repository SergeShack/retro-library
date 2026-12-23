"""Writes the licenses of everything built into the app for the given Rust targets.

python tools/licenses.py THIRD-PARTY-LICENSES.txt aarch64-apple-darwin x86_64-apple-darwin
"""
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LINE = "=" * 78


def crates(target):
    """Everything the app needs, without what only its tests need."""
    out = subprocess.run(
        ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target,
         "--manifest-path", str(ROOT / "src-tauri" / "Cargo.toml")],
        check=True, stdout=subprocess.PIPE).stdout
    meta = json.loads(out)
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    root = meta["resolve"]["root"]
    seen, todo = {root}, [root]
    while todo:
        for d in nodes[todo.pop()]["deps"]:
            if any(k["kind"] != "dev" for k in d["dep_kinds"]) and d["pkg"] not in seen:
                seen.add(d["pkg"])
                todo.append(d["pkg"])
    return {p["id"]: p for p in meta["packages"] if p["id"] in seen - {root}}


def main(out, targets):
    found = {}
    for t in targets:
        found.update(crates(t))
    listed, texts, bare = [], {}, []
    for p in sorted(found.values(), key=lambda p: (p["name"], p["version"])):
        name, terms = f"{p['name']} {p['version']}", p["license"] or "see the text below"
        listed.append(f"  {name}: {terms}")
        folder = Path(p["manifest_path"]).parent
        files = sorted(f for f in folder.iterdir() if f.is_file() and re.match(r"(licen[sc]e|copying|copyright|notice|unlicense)", f.name, re.I))
        for f in files:
            text = f.read_text("utf-8", "replace").replace("\r\n", "\n").strip()
            names = texts.setdefault(text, [])
            if name not in names:
                names.append(name)
        if not files:
            bare.append(f"  {name} ({terms})")
    parts = [
        "THIRD-PARTY LICENSES\n\nRetro Library includes the software and fonts below. Rust crates and their license terms:\n",
        "\n".join(listed),
        "\nSource code of every crate: https://crates.io/crates/<name>\n",
        "Crates that ship no license file of their own (terms as declared above):",
        "\n".join(bare) + "\n",
    ]
    own = [("TortOS (cover matching rules in src-tauri/src/scrape.rs)", ROOT / "tools/licenses/TortOS.txt")]
    own += [(f"Font {f.stem.removeprefix('OFL-')}", f) for f in sorted((ROOT / "ui/fonts").glob("OFL-*.txt"))]
    sections = [(title, f.read_text("utf-8").strip()) for title, f in own]
    sections += [(", ".join(names), text) for text, names in texts.items()]
    parts += [f"{LINE}\n{title}\n{LINE}\n\n{text}\n" for title, text in sections]
    Path(out).write_text("\n".join(parts), "utf-8", newline="\n")
    print(f"{len(found)} crates, {len(bare)} without a license file, {len(texts)} different texts")


if __name__ == "__main__":
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    main(sys.argv[1], sys.argv[2:])
