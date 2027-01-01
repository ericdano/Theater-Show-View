#!/usr/bin/env python3
"""Write static/licenses.txt: the license of every open-source library built
into the app (Rust crates and the JavaScript bundled into the window), which
their licenses (MIT, Apache, BSD, ...) require to ship with the app.

Run after changing dependencies:  python3 scripts/licenses.py
"""

import json
import pathlib
import subprocess
from collections import defaultdict

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "static" / "licenses.txt"
# JavaScript that ends up in the app's window (build tools are not shipped).
NPM = ["svelte", "@sveltejs/kit", "@tauri-apps/api", "@tauri-apps/plugin-dialog", "@tauri-apps/plugin-opener"]
NAMES = ("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE")


def license_files(folder: pathlib.Path):
    found = [p for p in sorted(folder.iterdir()) if p.is_file() and p.name.upper().startswith(NAMES)]
    return [(p.name, p.read_text(encoding="utf-8", errors="replace").strip()) for p in found]


def rust():
    meta = json.loads(subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--manifest-path", str(ROOT / "Cargo.toml")],
        check=True, capture_output=True, text=True).stdout)
    # Only crates the app actually links: walk the resolved graph from the app crate.
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    pkgs = {p["id"]: p for p in meta["packages"]}
    app = next(p["id"] for p in meta["packages"] if p["name"] == "cueview" and p["source"] is None)
    seen, todo = set(), [app]
    while todo:
        i = todo.pop()
        if i in seen:
            continue
        seen.add(i)
        for d in nodes[i]["deps"]:
            if any(k["kind"] is None for k in d["dep_kinds"]):  # normal deps, not build/dev
                todo.append(d["pkg"])
    for i in sorted(seen, key=lambda i: pkgs[i]["name"]):
        p = pkgs[i]
        if p["source"] is None:
            continue
        yield p["name"], p["version"], p.get("license") or "see below", license_files(pathlib.Path(p["manifest_path"]).parent)


def npm():
    for name in NPM:
        folder = ROOT / "node_modules" / name
        meta = json.loads((folder / "package.json").read_text())
        yield name, meta["version"], meta.get("license", "see below"), license_files(folder)


def main():
    # Identical license texts are printed once, after every library using them.
    by_text = defaultdict(list)
    missing = []
    for name, version, spdx, files in list(rust()) + list(npm()):
        if not files:
            missing.append(f"{name} {version} ({spdx})")
            continue
        for fname, text in files:
            by_text[text].append(f"{name} {version} ({spdx}, {fname})")
    parts = [
        "Theater Show View is free software, licensed under the GNU General Public License,\n"
        "version 3 or later. It is built with the open-source libraries below.\n",
        # Talk's voice chat is based on Mumble. The Mumble crates are local (not from
        # crates.io), so the walk above skips them; Mumble's BSD licence asks that its
        # notice ship with the app.
        "=" * 72 + "\n"
        "Mumble (https://www.mumble.info): the voice chat in Talk is based on Mumble,\n"
        "the free, open-source voice chat software by The Mumble Developers. It uses\n"
        "Mumble's protocol (1.5) and code ported from Mumble, such as its voice\n"
        "encryption, by way of TheaterTalk's crates (mumble-core, mumble-server,\n"
        "mumble-audio). Theater Show View is not affiliated with or endorsed by the\n"
        "Mumble project.\n" + "-" * 72 + "\n"
        + (ROOT / "crates" / "mumble-core" / "proto" / "LICENSE.mumble").read_text(encoding="utf-8").strip() + "\n",
    ]
    for text, users in sorted(by_text.items(), key=lambda kv: kv[1][0].lower()):
        parts.append("=" * 72 + "\n" + "\n".join(users) + "\n" + "-" * 72 + "\n" + text + "\n")
    if missing:
        parts.append("=" * 72 + "\nLicensed as stated (no license file in the package):\n" + "\n".join(missing) + "\n")
    OUT.write_text("\n".join(parts), encoding="utf-8")
    libs = sum(len(u) for u in by_text.values())
    print(f"wrote {OUT.relative_to(ROOT)}: {libs} license files, {len(by_text)} distinct texts, {len(missing)} without a file")


if __name__ == "__main__":
    main()
