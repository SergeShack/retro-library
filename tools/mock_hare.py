#!/usr/bin/env python3
"""Tiny stand-in for TortOS "Over The Hare" for local testing.

    python tools/mock_hare.py [port] [sdcard_dir] [--companion | --old-companion]   (PIN is 1234)

With --companion it answers like the Android app: /api/info and /api/saveplace
(a handheld with RetroArch's VBA Next and GBA DS); --old-companion lacks saveplace.

Mirrors the bits the app uses: /api/auth, list, file (GET/PUT, Content-Length
only, no chunked), mkdir. roms/ -> <dir>/Roms, states/ -> <dir>/.userdata/shared/.tortos
"""
import json, os, secrets, shutil, sys, urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 8080
ROOT = os.path.abspath(sys.argv[2] if len(sys.argv) > 2 else "mock-sdcard")
COMPANION = any(a.endswith("companion") for a in sys.argv)
SAVEPLACE = "--companion" in sys.argv
ROOTS = {"roms": "Roms", "saves": "Saves", "bios": "Bios", "states": ".userdata/shared/.tortos"}
TOKEN = secrets.token_hex(8)  # a new one each start, like the real one

def resolve(p):
    p = p.strip("/")
    head, _, rest = p.partition("/")
    if head not in ROOTS or ".." in p.split("/"):
        return None
    return os.path.join(ROOT, ROOTS[head], *[x for x in rest.split("/") if x])

class H(BaseHTTPRequestHandler):
    def reply(self, code, body=b"", ctype="text/plain", extra=None):
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        for k, v in (extra or {}).items():
            self.send_header(k, v)
        self.end_headers()
        self.wfile.write(body)

    def parse(self):
        u = urllib.parse.urlsplit(self.path)
        q = urllib.parse.parse_qs(u.query)
        return u.path, q.get("p", [""])[0], q

    def authed(self):
        if f"hare={TOKEN}" in (self.headers.get("Cookie") or ""):
            return True
        self.reply(401, b"auth")
        return False

    def body(self):
        if self.headers.get("Transfer-Encoding"):
            return None
        n = self.headers.get("Content-Length")
        return self.rfile.read(int(n)) if n is not None else None

    def do_POST(self):
        path, p, q = self.parse()
        if path == "/api/auth":
            pin = (self.body() or b"").decode().strip()
            if pin == "1234":
                return self.reply(200, b"ok", extra={"Set-Cookie": f"hare={TOKEN}; Path=/; HttpOnly"})
            return self.reply(403, b"bad pin")
        if not self.authed():
            return
        self.body()
        if path == "/api/delete":
            d = resolve(p)
            if d is None:
                return self.reply(403)
            if not os.path.exists(d):
                return self.reply(404, b"not there")
            try:
                os.rmdir(d) if os.path.isdir(d) else os.remove(d)
            except OSError:
                return self.reply(409, b"that folder is not empty")
            return self.reply(200, b"ok")
        if path == "/api/mkdir":
            d = resolve(p)
            if d is None:
                return self.reply(400)
            if os.path.isdir(d):
                return self.reply(409, b"exists")
            os.makedirs(d)
            return self.reply(200)
        self.reply(404)

    def do_GET(self):
        path, p, _ = self.parse()
        if path == "/" and not COMPANION:
            return self.reply(200, b"<!doctype html><title>Over The Hare</title>Mock console", "text/html")
        if not self.authed():
            return
        if path == "/api/info" and COMPANION:
            return self.reply(200, b'{"kind":"retrolibrary-companion","version":"mock","apps":false}', "application/json")
        if path == "/api/saveplace" and SAVEPLACE:
            kind, system, stem = p.split("/")
            def place(name, app, dest):
                f = resolve(f"{kind}/{system}/{name}")
                there = os.path.isfile(f)
                return {"name": name, "app": app, "dest": f"/storage/emulated/0/{dest}/{name}", "exists": there,
                        "size": os.path.getsize(f) if there else 0, "mtime": 0}
            if kind == "states":
                places = [place(stem + ".state", "RetroArch", "RetroArch/states/VBA Next")]
            else:
                places = [place(stem + ".srm", "RetroArch", "RetroArch/saves/VBA Next")]
                if system == "Game Boy Advance":
                    places.append(place(stem + ".sav", "GBA DS", "Games/gba"))
            return self.reply(200, json.dumps({"places": places, "note": None}).encode(), "application/json")
        if path == "/api/space" and SAVEPLACE:
            u = shutil.disk_usage(ROOT)
            return self.reply(200, json.dumps({"volumes": [{"name": "SD card", "free": u.free, "total": u.total}]}).encode(), "application/json")
        if path in ("/api/info", "/api/saveplace", "/api/space"):
            return self.reply(404)
        d = resolve(p)
        if d is None:
            return self.reply(400)
        if path == "/api/list":
            if not os.path.isdir(d):
                return self.reply(404)
            entries = [{"name": n, "path": p.rstrip("/") + "/" + n, "dir": os.path.isdir(os.path.join(d, n)),
                        "size": os.path.getsize(os.path.join(d, n))} for n in sorted(os.listdir(d)) if not n.startswith(".")]
            return self.reply(200, json.dumps({"path": p, "entries": entries}).encode(), "application/json")
        if path == "/api/file":
            if not os.path.isfile(d):
                return self.reply(404)
            return self.reply(200, open(d, "rb").read(), "application/octet-stream")
        self.reply(404)

    def do_PUT(self):
        path, p, _ = self.parse()
        if not self.authed():
            return
        data = self.body()
        if data is None:
            return self.reply(411, b"Content-Length required")
        d = resolve(p)
        if path != "/api/file" or d is None:
            return self.reply(400)
        if not os.path.isdir(os.path.dirname(d)):
            return self.reply(404, b"no parent")
        with open(d + ".part", "wb") as f:
            f.write(data)
        os.replace(d + ".part", d)
        print(f"PUT {p} ({len(data)} bytes)", flush=True)
        self.reply(200)

if __name__ == "__main__":
    os.makedirs(os.path.join(ROOT, "Roms"), exist_ok=True)
    print(f"mock Over The Hare on :{PORT}, PIN 1234, card at {ROOT}", flush=True)
    ThreadingHTTPServer(("0.0.0.0", PORT), H).serve_forever()
