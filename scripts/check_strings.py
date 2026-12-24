#!/usr/bin/env python3
"""Checks each translation of the app's words against the English ones.

    python3 scripts/check_strings.py [RES_DIR]     (default: android/app/src/main/res)

For every language: the same entries as the English file (less those marked translatable="false"),
the same placeholders in each string and plural item, the plural forms the language uses, valid
XML and no unescaped apostrophes. Exits 1 if anything is wrong.
"""
import os
import re
import sys
import xml.etree.ElementTree as ET

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
RES = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, 'android/app/src/main/res')
# The plural forms (CLDR) each language's plurals must give.
PLURALS = {
    'b+zh+Hans': {'other'}, 'b+zh+Hant': {'other'}, 'ja': {'other'}, 'ko': {'other'},
    'es': {'one', 'many', 'other'}, 'pt': {'one', 'many', 'other'}, 'fr': {'one', 'many', 'other'},
    'de': {'one', 'other'}, 'ru': {'one', 'few', 'many', 'other'},
}
PH = re.compile(r'%(?:(\d+)\$)?[-#+ 0,(]*\d*(?:\.\d+)?([sdf%])')

def placeholders(text):
    found = []
    for m in PH.finditer(text or ''):
        if m.group(2) == '%':
            found.append('%%')
        else:
            found.append((m.group(1) or '?') + m.group(2))
    return sorted(found)

def load(path):
    root = ET.parse(path).getroot()
    out = {}
    for el in root:
        if el.tag == 'string':
            out[el.get('name')] = ('s', el.get('translatable') != 'false', ''.join(el.itertext()), None)
        elif el.tag == 'plurals':
            items = {i.get('quantity'): ''.join(i.itertext()) for i in el}
            out[el.get('name')] = ('p', el.get('translatable') != 'false', None, items)
    return out

def unescaped_apostrophe(path):
    text = open(path, encoding='utf-8').read()
    # Comments may span lines: blank them out, keeping the line breaks.
    text = re.sub(r'<!--.*?-->', lambda m: '\n' * m.group(0).count('\n'), text, flags=re.S)
    bad = []
    for n, line in enumerate(text.split('\n'), 1):
        body = re.sub(r'<[^>]+>', '', line)
        if re.search(r"(?<!\\)'", body):
            bad.append(n)
    return bad

src = load(os.path.join(RES, 'values/strings.xml'))
want = {k: v for k, v in src.items() if v[1]}
ok = True
for folder, cats in PLURALS.items():
    path = os.path.join(RES, f'values-{folder}/strings.xml')
    if not os.path.exists(path):
        print(f'{folder}: missing'); ok = False; continue
    try:
        tr = load(path)
    except ET.ParseError as e:
        print(f'{folder}: XML error {e}'); ok = False; continue
    problems = []
    for name in want.keys() - tr.keys():
        problems.append(f'missing {name}')
    for name in tr.keys() - want.keys():
        problems.append(f'extra {name}')
    for name, (kind, _, text, items) in want.items():
        if name not in tr:
            continue
        tkind, _, ttext, titems = tr[name]
        if tkind != kind:
            problems.append(f'{name}: string/plurals mismatch'); continue
        if kind == 's':
            if placeholders(ttext) != placeholders(text):
                problems.append(f'{name}: {placeholders(ttext)} for {placeholders(text)}')
        else:
            ref = placeholders(items['other'])
            if set(titems) != cats:
                problems.append(f'{name}: quantities {sorted(titems)} for {sorted(cats)}')
            for q, t in titems.items():
                if placeholders(t) != ref:
                    problems.append(f'{name}[{q}]: {placeholders(t)} for {ref}')
    bad = unescaped_apostrophe(path)
    if bad:
        problems.append(f'unescaped apostrophe on lines {bad}')
    print(f'{folder}: {len(tr)} entries, ' + ('ok' if not problems else f'{len(problems)} problems'))
    for p in problems:
        print('   ', p)
    ok = ok and not problems
sys.exit(0 if ok else 1)
