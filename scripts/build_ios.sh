#!/usr/bin/env bash
# Run from the repository root. Xcode calls --engine before linking the app.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-3}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
export IPHONEOS_DEPLOYMENT_TARGET=17.0
build=(cargo build --release --locked -p timestack-ios)

case "${1:---libraries}" in
    --simulator-build|--simulator-test)
        action=$1
        shift
        options=(-project ios/Timestack.xcodeproj -scheme Timestack -configuration Debug
                 -destination "platform=iOS Simulator,name=${DEVICE:-iPhone 17},OS=latest"
                 -derivedDataPath "$PWD/ios/DerivedData" CODE_SIGNING_ALLOWED=NO)
        if [[ "$action" == --simulator-build ]]; then
            xcodebuild "${options[@]}" build-for-testing
        else
            xcodebuild "${options[@]}" -parallel-testing-enabled NO \
                -resultBundlePath "${RESULTS:-Phone}.xcresult" "$@" test-without-building
        fi
        ;;
    --words|--check)
        if [[ "$1" == --check ]]; then
            # The web and iOS libraries use the same subset of core. Keep using
            # the same notices only as long as all shipped crates agree.
            shipped_crates() {
                cargo tree --locked -p "$1" --target "$2" -e normal,no-proc-macro \
                    --prefix none --format '{p}' | tail -n +2 | cut -d' ' -f1,2 | sort -u
            }
            web=$(shipped_crates timestack-web wasm32-unknown-unknown)
            ios=$(shipped_crates timestack-ios aarch64-apple-ios)
            if [[ "$web" != "$ios" ]]; then
                echo "iOS dependencies differ from web/licenses.txt. Review the notices." >&2
                exit 1
            fi
        fi
        python3 - "$1" <<'PY'
import csv
import json
import re
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

keys = set("""
back close ok cancel next share settings not_finished photos duration_seconds duration_minutes
duration_minutes_seconds about_left comparing_percent kind_trails kind_comet
kind_average kind_median kind_darkest kind_hdr kind_trails_text kind_comet_text kind_average_text
kind_median_text kind_darkest_text kind_hdr_text style_plain style_plain_text style_comet_text
style_trails style_trails_text style_average style_average_text style_darkest style_darkest_text
title_time_lapse title_comet_time_lapse title_trails_time_lapse title_average_time_lapse
title_darkest_time_lapse title_both home_stack home_stack_text home_time_lapse home_time_lapse_text
home_both home_both_text home_empty home_recent unfinished_stack unfinished_time_lapse unfinished_both
unfinished_done unfinished_stopped unfinished_stopped_video start_again carry_on discard new_stack new_time_lapse
new_both step_photos step_stack step_save step_style step_video make_time_lapse make_both stack_photos
keep_at_least_2 up_to_photos_for_this choose_photos a_folder first_to_last choose_again tap_to_leave_out
left_out keep_all keep_this_photo leave_this_photo_out left_out_mark what_to_make style line_up line_up_text
median_too_many trails_fade_over longer_trails picture save_as jpeg jpeg_text tiff best_for_average tiff_text
video plain_time_lapse plain_only size size_4k size_hd frames_per_second fps chosen
video_so_far stack_so_far reading_first_photos saving_result percent skipped stop_time_lapse
stop_stacking stop_text stop keep_going cannot_show play delete photos_skipped
summary_time_lapse_fps summary_video_fps made_in appearance theme_system theme_light theme_dark theme_text
language language_text where_saved privacy privacy_text about about_version about_source
licenses notify_done_of no_room video_failed no_video does_not_fit blurred_photos
none_stacked_because cannot_encode video_smaller could_not_open
""".split())
app = Path("ios/App")
with open("ios/Words.tsv", encoding="utf-8") as file:
    rows = csv.DictReader(file, delimiter="\t")
    languages = rows.fieldnames[1:]
    extra = {row.pop("key"): row for row in rows}
assert len(languages) == 10 and all(set(row) == set(languages) and all(row.values()) for row in extra.values())
strings = {}
common = {}
def unit(s):
    s = re.sub(r"\\(.)", lambda m: {"n":"\n", "t":"\t"}.get(m[1], m[1]), s)
    s = re.sub(r"(%(?:\d+\$)?)s", r"\1@", s)
    return {"stringUnit": {"state":"translated", "value":s}}

for lang in languages:
    name = "values" if lang == "en" else "values-" + ("b+" + lang.replace("-", "+") if "-" in lang else lang)
    words = common.copy()
    for entry in ET.parse(Path("android/app/src/main/res") / name / "strings.xml").getroot():
        key = entry.get("name")
        if key not in keys:
            continue
        if entry.tag == "plurals":
            words[key] = {"variations":{"plural":{item.get("quantity"): unit(item.text) for item in entry}}}
        else:
            words[key] = unit(entry.text)
        if entry.get("translatable") == "false":
            common[key] = words[key]
    if keys - words.keys():
        sys.exit(f"Missing in {lang}: {keys - words.keys()}")
    for key, row in extra.items():
        if re.findall(r"%[sd]", row[lang]) != re.findall(r"%[sd]", row["en"]):
            sys.exit(f"{lang}: wrong placeholders in {key}")
        words[key] = unit(row[lang])
    for key, value in words.items():
        strings.setdefault(key, {"extractionState":"manual", "localizations":{}})["localizations"][lang] = value

source = "\n".join(f.read_text(encoding="utf-8") for f in app.glob("*.swift"))
literal = set(re.findall(r'(?:word|countWord)\("([a-z0-9_]*[a-z0-9])"', source))
if literal - strings.keys():
    sys.exit(f"Missing iOS words: {literal - strings.keys()}")

def catalogue(name, entries):
    file = app / (name + ".xcstrings")
    data = {"sourceLanguage":"en", "strings":dict(sorted(entries.items())), "version":"1.0"}
    if sys.argv[1] == "--check":
        if json.loads(file.read_text(encoding="utf-8")) != data:
            sys.exit(f"{name} needs scripts/build_ios.sh --words")
    else:
        file.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"{name}: {len(entries)} entries, {len(languages)} languages")

purpose = "NSPhotoLibraryAddUsageDescription"
catalogue("InfoPlist", {purpose: strings.pop(purpose)})
catalogue("Localizable", strings)
PY
        ;;
    --libraries)
        "${build[@]}" --target aarch64-apple-ios --target aarch64-apple-ios-sim
        ;;
    --engine)
        case "$PLATFORM_NAME" in
            iphoneos) triple=aarch64-apple-ios ;;
            iphonesimulator) triple=aarch64-apple-ios-sim ;;
            *) echo "Unsupported platform: $PLATFORM_NAME" >&2; exit 1 ;;
        esac
        "${build[@]}" --target "$triple"
        cp "$CARGO_TARGET_DIR/$triple/release/libtimestack_ios.a" "$BUILT_PRODUCTS_DIR/"
        ;;
    --test)
        "${build[@]}" --lib --example ios_reference
        cargo test --release --locked -p timestack-ios
        export IOS_REFERENCE
        IOS_REFERENCE=$(mktemp -d "$CARGO_TARGET_DIR/ios-reference.XXXXXX")
        trap 'rm -rf "$IOS_REFERENCE"' EXIT
        "$CARGO_TARGET_DIR/release/examples/ios_reference" "$IOS_REFERENCE"
        swift test --package-path ios -j 3 -Xlinker "-L$CARGO_TARGET_DIR/release"
        swiftc -frontend -parse ios/Package.swift
        for file in ios/{App,Sources/*,Tests/*,UITests}/*.swift; do
            swiftc -frontend -parse -target arm64-apple-ios17.0 "$file"
            swiftc -frontend -parse -target arm64-apple-ios17.0-simulator -D DEBUG "$file"
        done
        ;;
    *) echo "Usage: scripts/build_ios.sh [--libraries | --test | --words | --check | --simulator-build | --simulator-test | --engine]" >&2; exit 2 ;;
esac
