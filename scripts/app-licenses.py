#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Writes the licences an app of the kit has to bring along: kit/flutter/kernoid_bridge/licenses/rust.txt, of all that is in the
bridge's library, and kit/flutter/kernoid_ui/licenses/looks.txt, of the fonts and icons. The pubspecs of the two packages name
them (`flutter: licenses:`), so Flutter puts them into every app beside those of its Dart packages, and the page
`LicensesPage` of kernoid_shell shows them.

In rust.txt: every crate the library is built of on any system the apps are for (without what only builds or tests it), what
such a crate has in it of others, the four crates of hayro in the bridge with their fonts and colour profiles, and Rust's
standard library. kernoid's own crates are not in it: their licence is that of the Dart packages. Where a crate may be taken
under one of several licences, the text of one is enough.

A crate that brings no text needs one in kit/flutter/kernoid_bridge/licenses/crates and a line in BY_HAND: without it the
script fails. `--check` compares instead of writing (CI's job `flutter`). It needs the toolchain the bridge names, whose
list of the standard library it reads.

    python3 scripts/app-licenses.py [--check]
"""

import html
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BRIDGE = ROOT / "kit/flutter/kernoid_bridge"
UI = ROOT / "kit/flutter/kernoid_ui"
CRATE = BRIDGE / "rust"
HAYRO = BRIDGE / "hayro"
RUST_OUT = BRIDGE / "licenses/rust.txt"
LOOKS_OUT = UI / "licenses/looks.txt"

# What the apps are built for (docs/practices.md of falkoss/starterpack, "Platforms").
TARGETS = [
    "aarch64-apple-darwin",
    "aarch64-apple-ios",
    "aarch64-linux-android",
    "aarch64-unknown-linux-gnu",
    "x86_64-pc-windows-msvc",
    "x86_64-unknown-linux-gnu",
]

# Crates that bring no text: its file in licenses/crates, taken from the crate's repository.
BY_HAND = {
    "alloc-stdlib": "alloc-stdlib",
    "bitfields": "bitfields",
    "bitfields-impl": "bitfields",
    "block2": "objc2",
    "crc24": "crc24",
    "cx448": "cx448",
    "dart-sys": "dart-sys",
    "flutter_rust_bridge": "flutter_rust_bridge",
    "flutter_rust_bridge_macros": "flutter_rust_bridge",
    "jni": "jni",
    "jni-macros": "jni",
    "jni-sys-macros": "jni-sys-macros",
    "objc2": "objc2",
    "objc2-encode": "objc2",
    "objc2-foundation": "objc2",
    "rustls-platform-verifier-android": "rustls-platform-verifier-android",
}

SEPARATOR = "\n" + "-" * 80 + "\n"
TEXT = re.compile(r"(un)?licen[cs]e|copying|notice|copyright", re.I)
CODE = {".rs", ".go", ".pl", ".py", ".c", ".h", ".json", ".toml"}
# Folders of a crate that are not in the library.
APART = {"tests", "test", "benches", "examples", "fuzz"}


def read(path):
    return path.read_text(encoding="utf-8", errors="replace")


def crates():
    """What the library is made of on any of the systems, each crate once."""
    found = {}
    for target in TARGETS:
        out = subprocess.run(
            ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target],
            cwd=CRATE,
            check=True,
            capture_output=True,
            text=True,
        ).stdout
        meta = json.loads(out)
        packages = {p["id"]: p for p in meta["packages"]}
        nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
        waiting, seen = [meta["resolve"]["root"]], set()
        while waiting:
            package = waiting.pop()
            if package in seen:
                continue
            seen.add(package)
            found[package] = packages[package]
            for dependency in nodes[package]["deps"]:
                if any(kind["kind"] is None for kind in dependency["dep_kinds"]):
                    waiting.append(dependency["pkg"])
    return sorted(found.values(), key=lambda p: (p["name"], p["version"]))


def chosen(files, licence):
    """Of the texts in one folder those that are needed: all, or one of those to choose from and the notices."""
    if len(files) < 2 or not re.search(r"\bOR\b|/", licence) or re.search(r"\bAND\b", licence):
        return files
    notices = [f for f in files if re.match(r"notice|copyright", f.name, re.I)]
    others = [f for f in files if f not in notices]
    for wanted in ("MIT", "BSD", "ISC", "ZLIB"):
        if one := [f for f in others if wanted in f.name.upper()]:
            return one + notices
    return [f for f in others if "APACHE" not in f.name.upper()] + notices or files


def texts_of(package):
    """The texts a crate brings: its own, and those of others whose code is in it."""
    folder = Path(package["manifest_path"]).parent
    folders = {}
    for path in sorted(folder.rglob("*")):
        inside = path.relative_to(folder)
        if TEXT.search(path.name) and path.is_file() and path.suffix not in CODE and not APART & set(inside.parts[:-1]):
            folders.setdefault(inside.parent, []).append(path)
    licence = package["license"] or ""
    own = [read(f) for f in chosen(folders.pop(Path("."), []), licence)]
    if not own:
        name = BY_HAND.get(package["name"])
        if name is None:
            sys.exit(f"app-licenses: {package['name']} {package['version']} ({licence}) brings no text: see BY_HAND")
        own = [read(BRIDGE / "licenses/crates" / f"{name}.txt")]
    for files in folders.values():
        # What lies in a crate is under its own licence: a choice only where the names offer one.
        names = " ".join(f.name.upper() for f in files)
        own += [read(f) for f in chosen(files, "MIT OR Apache-2.0" if "MIT" in names and "APACHE" in names else "")]
    return own


def of_hayro():
    """The four crates of hayro in the bridge, and what is in them."""
    apache = read(HAYRO / "LICENSE-APACHE")
    fonts = re.sub(r"^// ?", "", read(HAYRO / "hayro-font/assets/LICENSE_FOXIT"), flags=re.M)
    kurbo = read(HAYRO / "LICENSE-MIT").replace("The Hayro Authors", "2018 the Kurbo Authors")
    return [
        ("hayro", read(HAYRO / "LICENSE-MIT")),
        ("kurbo (in hayro)", kurbo),
        ("pdf.js (in hayro)", "Copyright 2012 Mozilla Foundation\n\nChanged: ported to Rust for hayro.\n\n" + apache),
        ("Foxit fonts (in hayro)", fonts + "\nOriginal code copyright 2014 Foxit Software Inc. http://www.foxitsoftware.com\n"),
        ("Compact ICC Profiles (in hayro)", read(HAYRO / "hayro-interpret/assets/CGATS_LICENSE.txt")),
    ]


def of_the_standard_library():
    """What Rust says about its standard library, in the toolchain: its own licence and those of the crates in it."""
    wanted = re.search(r'^channel = "(.+)"', read(CRATE / "rust-toolchain.toml"), re.M)[1]
    version = subprocess.run(["rustc", "--version"], cwd=CRATE, check=True, capture_output=True, text=True).stdout
    if version.split()[1] != wanted:
        sys.exit(f"app-licenses: Rust {wanted} is needed, not {version.strip()}")
    root = subprocess.run(["rustc", "--print", "sysroot"], cwd=CRATE, check=True, capture_output=True, text=True).stdout
    docs = Path(root.strip()) / "share/doc/rust"
    page = read(docs / "COPYRIGHT-library.html")
    mit = read(docs / "licenses/MIT.txt")
    own = "Copyright (c) The Rust Project Developers (see https://thanks.rust-lang.org)\n"
    own += "Copyright (c) 2014 Alex Crichton\nCopyright (c) 2019 The Crossbeam Project Developers\n\n"
    entries = [
        ("Rust's standard library", own + mit[mit.index("Permission is hereby") :]),
        ("Unicode's data (in Rust's standard library)", read(docs / "licenses/Unicode-3.0.txt")),
    ]
    for part in page.split("<h3>📦 ")[1:]:
        name = html.unescape(part[: part.index("</h3>")])
        licence = html.unescape(re.sub(r"<[^>]*>", "", re.search(r"<b>License:</b>(.*?)</p>", part, re.S)[1]))
        files = re.findall(r"<summary><code>(.*?)</code></summary>\s*<pre>\n?(.*?)</pre>", part, re.S)
        paths = {Path(html.unescape(file)): html.unescape(text) for file, text in files}
        entries += [(f"{name} (in Rust's standard library)", paths[f]) for f in chosen(list(paths), licence)]
    return entries


def tidy(text):
    """The text with the line ends and the quiet of a plain file; the line that parts licences may not be in it."""
    lines = [line.rstrip() for line in text.replace("\r\n", "\n").replace("\ufeff", "").split("\n")]
    lines = ["-" * 79 if re.fullmatch(r"-{80}", line) else line for line in lines]
    return "\n".join(lines).strip("\n")


def joined(entries):
    """As Flutter reads it: the names, an empty line, the text – each text once, for all it belongs to."""
    names = {}
    for name, text in entries:
        names.setdefault(tidy(text), set()).add(name)
    parts = sorted("\n".join(sorted(who)) + "\n\n" + text for text, who in names.items())
    return SEPARATOR.join(parts) + "\n"


def rust():
    entries = []
    for package in crates():
        if package["source"] is None:
            if not Path(package["manifest_path"]).is_relative_to(HAYRO) and package["license"] != "MIT":
                sys.exit(f"app-licenses: {package['name']} is ours and not MIT")
            continue
        entries += [(package["name"], text) for text in texts_of(package)]
    return joined(entries + of_hayro() + of_the_standard_library())


def looks():
    return joined([
        ("IBM Plex", read(UI / "assets/fonts/OFL.txt")),
        ("Lucide", read(UI / "assets/icons/LICENSE")),
    ])


def main():
    stale = []
    for path, content in ((RUST_OUT, rust()), (LOOKS_OUT, looks())):
        where = path.relative_to(ROOT)
        if "--check" in sys.argv[1:]:
            if not path.exists() or read(path) != content:
                stale.append(str(where))
            continue
        path.parent.mkdir(exist_ok=True)
        path.write_text(content, encoding="utf-8")
        print(f"wrote {where}: {content.count(SEPARATOR) + 1} texts, {len(content.encode()) // 1024} KB")
    if stale:
        sys.exit(f"app-licenses: {', '.join(stale)} not current – run scripts/app-licenses.py")


if __name__ == "__main__":
    main()
