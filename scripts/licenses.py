#!/usr/bin/env python3
"""Writes the licences of everything inside the app, shown under Settings, About.

    scripts/licenses.py            write android/app/src/main/assets/licenses.txt
    scripts/licenses.py --check    fail if that file is out of date (CI runs this)

The Rust crates and their licence files come from Cargo.lock and the crates' own sources. The
Android libraries are listed below: update ANDROID after adding one from outside AndroidX or Kotlin.
A crate offered under several licences is used under MIT where it can be.

In the file, a line starting with "# " is a heading; blank lines separate paragraphs.
"""

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "android/app/src/main/assets/licenses.txt"
TARGET = "aarch64-linux-android"
OWN = {"timestack-core", "timestack-jni"}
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

rawler, which reads raw files, is used under the GNU Lesser General Public License, version 2.1. Its source is at github.com/dnglab/dnglab. Timestack's complete source, with the scripts that build it, is at github.com/JingbiaoMei/Timestack, so anyone can build the app with a changed rawler.
"""


def cargo(*args):
    done = subprocess.run(["cargo", *args], cwd=ROOT, capture_output=True, encoding="utf-8")
    if done.returncode:
        sys.exit(f"cargo {args[0]} failed:\n{done.stderr}")
    return done.stdout


def shipped():
    """The crates linked into the app's library: (name, version) to the crate's metadata."""
    tree = cargo("tree", "--locked", "-p", "timestack-jni", "--target", TARGET,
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


def build():
    crates = shipped()
    by_name = {name: package for (name, _), package in crates.items()}
    groups = {}
    for (name, version), package in crates.items():
        files = licence_files(package) or licence_files(by_name[SAME_AS[name]])
        text = "\n\n".join(tidy(f.read_text(encoding="utf-8")) for f in files)
        key = re.sub(r"\s+", " ", text)
        groups.setdefault(key, (text, []))[1].append(f"{name} {version[1:]}")

    out = [INTRO.format(own=tidy((ROOT / "LICENSE").read_text(encoding="utf-8")))]
    for text, names in sorted(groups.values(), key=lambda g: g[1][0].lower()):
        out.append(f"# {', '.join(names)}\n\n{text}\n")

    mit = tidy((ROOT / "LICENSE").read_text(encoding="utf-8"))
    out.append("# Rust standard library\n\n"
               + re.sub(r"(?m)^Copyright.*$", "Copyright (c) The Rust Project Contributors", mit) + "\n")

    folder = Path(by_name[APACHE_FROM]["manifest_path"]).parent
    apache = tidy((folder / "LICENSE-APACHE").read_text(encoding="utf-8"))
    assert "Apache License" in apache[:200], "not the Apache License"
    out.append("# Android libraries\n\n" + "\n\n".join(ANDROID) + "\n\n" + apache + "\n")
    return "\n".join(out), len(crates)


def main():
    if sys.argv[1:] not in ([], ["--check"]):
        sys.exit(__doc__)
    text, count = build()
    if sys.argv[1:]:
        if not OUT.exists() or OUT.read_text(encoding="utf-8") != text:
            sys.exit(f"{OUT.relative_to(ROOT)} is out of date: run scripts/licenses.py")
        print(f"{count} crates, up to date")
        return
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(text, encoding="utf-8", newline="\n")
    print(f"{count} crates, {len(text) // 1024} KB: {OUT.relative_to(ROOT)}")


main()
