#!/usr/bin/env python3
"""Writes the licences of everything inside the apps: shown under Settings, About on Android, and linked
from the web app's page. The desktop app's list covers the stacking engine only: the rest is in
desktop/THIRD_PARTY_NOTICES.md.

    scripts/licenses.py            write android/app/src/main/assets/licenses.txt, web/licenses.txt and
                                   desktop/ENGINE_LICENSES.txt
    scripts/licenses.py --check    fail if either is out of date (CI runs this)

The Rust crates and their licence files come from Cargo.lock and the crates' own sources. The
Android libraries are listed below: update ANDROID after adding one from outside AndroidX or Kotlin.
A crate offered under several licences is used under MIT where it can be.

In the files, a line starting with "# " is a heading; blank lines separate paragraphs.
"""

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# For each app: its file, its crate, and what that is built for.
APPS = [
    (ROOT / "android/app/src/main/assets/licenses.txt", "timestack-jni", "aarch64-linux-android"),
    (ROOT / "web/licenses.txt", "timestack-web", "wasm32-unknown-unknown"),
    (ROOT / "desktop/ENGINE_LICENSES.txt", "timestack-engine", "x86_64-pc-windows-msvc"),
]
OWN = {"timestack-core", "timestack-jni", "timestack-web", "timestack-engine"}
# Crates without a licence file of their own, and the crate of the same project that has it.
SAME_AS = {"alloc-stdlib": "alloc-no-stdlib"}
# The Apache License's text is taken from this crate.
APACHE_FROM = "rayon"

ANDROID = [
    "AndroidX (Jetpack Compose, Activity, Lifecycle, ExifInterface and the libraries they use)",
    "Kotlin standard library, kotlinx.coroutines, kotlinx.serialization and JetBrains annotations",
    "Guava ListenableFuture",
    "JSpecify",
    "Material Symbols (icons)",
]

INTRO = """\
# Timestack

{own}

# Libraries

Timestack includes the software below. This software is based in part on the work of the Independent JPEG Group.
"""

RAWLER = """
rawler, which reads raw files, is used under the GNU Lesser General Public License, version 2.1. Its source is at github.com/dnglab/dnglab. Timestack's complete source, with the scripts that build it, is at github.com/JingbiaoMei/Timestack, so anyone can build the app with a changed rawler.
"""


def cargo(*args):
    done = subprocess.run(["cargo", *args], cwd=ROOT, capture_output=True, encoding="utf-8")
    if done.returncode:
        sys.exit(f"cargo {args[0]} failed:\n{done.stderr}")
    return done.stdout


def shipped(crate, target):
    """The crates linked into an app's library: (name, version) to the crate's metadata."""
    tree = cargo("tree", "--locked", "-p", crate, "--target", target,
                 "-e", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}")
    names = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
    packages = json.loads(cargo("metadata", "--locked", "--format-version", "1"))["packages"]
    known = {(p["name"], "v" + p["version"]): p for p in packages}
    return {key: known[key] for key in sorted(names) if key[0] not in OWN}


def tidy(text):
    lines = [line.rstrip().expandtabs(4) for line in text.replace("\r\n", "\n").replace("\f", "\n").split("\n")]
    # A line of the text itself must not look like one of the file's headings.
    lines = [re.sub(r"^#+ ", "", line) for line in lines]
    return re.sub(r"\n{3,}", "\n\n", "\n".join(lines)).strip()


def licence_files(package):
    folder = Path(package["manifest_path"]).parent
    files = sorted(f for f in folder.iterdir() if re.match(r"(?i)(licen[cs]e|unlicense)", f.name))
    also = [f for f in files if "IJG" in f.name]
    mit = [f for f in files if "MIT" in f.name]
    rest = [f for f in files if not re.search(r"APACHE|UNLICENSE|IJG", f.name)]
    return (mit or rest or files) + also


def build(crate, target):
    crates = shipped(crate, target)
    by_name = {name: package for (name, _), package in crates.items()}
    groups = {}
    for (name, version), package in crates.items():
        files = licence_files(package) or licence_files(by_name[SAME_AS[name]])
        text = "\n\n".join(tidy(f.read_text(encoding="utf-8")) for f in files)
        key = re.sub(r"\s+", " ", text)
        groups.setdefault(key, (text, []))[1].append(f"{name} {version[1:]}")

    intro = INTRO.format(own=tidy((ROOT / "LICENSE").read_text(encoding="utf-8")))
    out = [intro + RAWLER if "rawler" in by_name else intro]
    for text, names in sorted(groups.values(), key=lambda g: g[1][0].lower()):
        out.append(f"# {', '.join(names)}\n\n{text}\n")

    mit = tidy((ROOT / "LICENSE").read_text(encoding="utf-8"))
    out.append("# Rust standard library\n\n"
               + re.sub(r"(?m)^Copyright.*$", "Copyright (c) The Rust Project Contributors", mit) + "\n")

    if "android" not in target:
        return "\n".join(out), len(crates)
    folder = Path(by_name[APACHE_FROM]["manifest_path"]).parent
    apache = tidy((folder / "LICENSE-APACHE").read_text(encoding="utf-8"))
    assert "Apache License" in apache[:200], "not the Apache License"
    out.append("# Android libraries\n\n" + "\n\n".join(ANDROID) + "\n\n" + apache + "\n")
    return "\n".join(out), len(crates)


def main():
    if sys.argv[1:] not in ([], ["--check"]):
        sys.exit(__doc__)
    for path, crate, target in APPS:
        text, count = build(crate, target)
        name = path.relative_to(ROOT)
        if sys.argv[1:]:
            if not path.exists() or path.read_text(encoding="utf-8") != text:
                sys.exit(f"{name} is out of date: run scripts/licenses.py")
            print(f"{name}: {count} crates, up to date")
            continue
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8", newline="\n")
        print(f"{name}: {count} crates, {len(text) // 1024} KB")


main()
