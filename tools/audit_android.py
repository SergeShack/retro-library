"""Looks up what the Android app is made of and built with in the OSV list of known vulnerabilities.

gradle -q buildEnvironment :app:buildEnvironment :app:dependencies > deps.txt
python tools/audit_android.py deps.txt

Fails when something inside the APK, or a library its tests use, is affected. The build tools
(the Android and Kotlin plugins bring them, and they never reach the handheld) only give a warning.
"""
import json
import re
import sys
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

API = "https://api.osv.dev/v1/"
APK = "releaseRuntimeClasspath"
TESTS = "releaseUnitTestRuntimeClasspath"


def packages(text):
    """{(name, version): the configurations it is in}, from the trees Gradle prints."""
    found, config = {}, ""
    for line in text.splitlines():
        if m := re.match(r"([A-Za-z_][\w-]*)( - .*|$)", line):
            config = m[1]
            continue
        m = re.match(r"[| ]*[+\\]--- ([\w.-]+:[\w.-]+)(?::(\S+))?(.*)$", line)
        if not m or re.search(r"\([cn]\)\s*$", line):  # a constraint, or not resolved on purpose
            continue
        if line.endswith(" FAILED"):
            sys.exit(f"Gradle could not resolve: {line}")
        chosen = re.search(r" -> ([\w.+-]+)", line)
        version = chosen[1] if chosen else m[2]
        if not version or not re.fullmatch(r"[\w.+-]+", version):
            sys.exit(f"No version in: {line}")
        found.setdefault((m[1], version), set()).add(config)
    return found


def ask(path, body=None):
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(API + path, data, {"Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=60) as r:
        return json.load(r)


def main():
    found = packages(Path(sys.argv[1]).read_text(encoding="utf-8"))
    configs = set().union(*found.values())
    for needed in (APK, TESTS, "classpath"):
        if needed not in configs:
            sys.exit(f"{needed} is missing: the list from Gradle is not complete")

    keys = sorted(found)
    results = ask("querybatch", {"queries": [
        {"package": {"ecosystem": "Maven", "name": n}, "version": v} for n, v in keys]})["results"]
    if len(results) != len(keys):
        sys.exit("OSV did not answer for every package")
    hits = {k: [v["id"] for v in r["vulns"]] for k, r in zip(keys, results) if r.get("vulns")}
    ids = sorted({i for h in hits.values() for i in h})
    with ThreadPoolExecutor(8) as pool:
        details = dict(zip(ids, pool.map(lambda i: ask("vulns/" + i), ids)))

    failed, build = False, 0
    for key, vulns in hits.items():
        where = "app" if APK in found[key] else "tests" if TESTS in found[key] else "build tools"
        if where == "build tools":
            build += 1
        else:
            failed = True
            print(f"::error::{key[0]} {key[1]} ({where}) has known vulnerabilities")
        print(f"[{where}] {key[0]} {key[1]}")
        for i in vulns:
            d = details[i]
            print(f"    {i} {d.get('database_specific', {}).get('severity', '')} {d.get('summary', '')}")
    if build:
        print(f"::warning::{build} packages of the Android build tools have known vulnerabilities. "
              "They are not in the APK; a newer Android Gradle Plugin or Kotlin may fix them.")
    print(f"{len(keys)} packages checked, {len(hits)} affected, {build} of them only in the build tools")
    sys.exit(failed)


if __name__ == "__main__":
    main()
