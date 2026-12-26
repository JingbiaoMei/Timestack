#!/usr/bin/env python3
"""Gathers the web app's words into one JSON file per language.

    scripts/web_words.py OUT_DIR

The words come from the Android app's translations and the web app's own (web/res), as far as the page
uses them: every name in web/index.html and web/js that is a name in either. Fails if the page asks for
words nobody wrote.
"""
import json
import re
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SOURCES = [ROOT / "android/app/src/main/res", ROOT / "web/res"]


def unescape(text):
    return re.sub(r"\\(.)", lambda m: {"n": "\n", "t": "\t"}.get(m.group(1), m.group(1)), text or "")


def read(folder, only_untranslated=False):
    words = {}
    for source in SOURCES:
        for e in ET.parse(source / folder / "strings.xml").getroot():
            if only_untranslated and e.get("translatable") != "false":
                continue
            if e.tag == "string":
                words[e.get("name")] = unescape(e.text)
            elif e.tag == "plurals":
                words[e.get("name")] = {i.get("quantity"): unescape(i.text) for i in e}
    return words


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    page = "\n".join(p.read_text(encoding="utf-8") for p in [ROOT / "web/index.html", *sorted((ROOT / "web/js").glob("*.js"))])
    english = read("values")
    asked = set(re.findall(r"\bt\(\s*'(\w+)'", page)) | set(re.findall(r'data-t="(\w+)"', page))
    missing = asked - english.keys()
    if missing:
        sys.exit(f"The page asks for words that do not exist: {', '.join(sorted(missing))}")
    used = asked | (set(re.findall(r"'(\w+)'", page)) & english.keys())
    unused = {n for n in read_own() if n not in used}
    if unused:
        sys.exit(f"web/res has words the page does not use: {', '.join(sorted(unused))}")
    for folder in sorted(p.parent.name for p in SOURCES[1].glob("values*/strings.xml")):
        tag = folder.removeprefix("values").removeprefix("-").removeprefix("b+").replace("+", "-") or "en"
        words = {**read("values", only_untranslated=True), **read(folder)}
        if used - words.keys():
            sys.exit(f"{folder}: no words for {', '.join(sorted(used - words.keys()))}")
        (out / f"{tag}.json").write_text(json.dumps({n: words[n] for n in sorted(used) if n in words}, ensure_ascii=False, separators=(",", ":")), encoding="utf-8")
    print(f"{len(used)} words in {len(list(out.glob('*.json')))} languages")


def read_own():
    return [e.get("name") for e in ET.parse(SOURCES[1] / "values/strings.xml").getroot()]


main()
