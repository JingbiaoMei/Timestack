#!/usr/bin/env bash
# Runs the test app on a phone over adb: installs the APK, copies test files into the app's
# folder, runs the tests (and optionally the heat test), and copies the results back.
#
#   scripts/phone_test.sh [--heat SECONDS] [--no-install] [FILE ...]
#
# The phone must be connected (USB, or `adb connect IP:PORT` for wireless debugging) and unlocked.
# With more than one phone connected, choose one with ANDROID_SERIAL (see `adb devices`).
# Results go to output/phone/<model>-<date>.json. Build the APK first: scripts/build_android.sh
set -euo pipefail
cd "$(dirname "$0")/.."

ADB="${ADB:-$HOME/Android/Sdk/platform-tools/adb}"
[ -x "$ADB" ] || ADB=adb
PKG=io.github.jingbiaomei.nightstack
APK=android/app/build/outputs/apk/debug/app-debug.apk

heat=0
install=1
files=()
while [ $# -gt 0 ]; do
  case "$1" in
    --heat) heat="$2"; shift 2 ;;
    --no-install) install=0; shift ;;
    -h | --help) sed -n 2,10p "$0"; exit 0 ;;
    *) files+=("$1"); shift ;;
  esac
done

"$ADB" get-state > /dev/null
model="$("$ADB" shell getprop ro.product.model | tr -d '\r' | tr -c 'A-Za-z0-9_\n-' '_')"
echo "Phone: $model"
if [ "$install" = 1 ]; then
  "$ADB" install -r "$APK"
fi

inbox="/sdcard/Android/data/$PKG/files/test-files"
"$ADB" shell mkdir -p "$inbox"
for f in "${files[@]}"; do
  "$ADB" push "$f" "$inbox/"
done

# Wake the screen; the app keeps it on while it runs.
"$ADB" shell input keyevent KEYCODE_WAKEUP || true

run=tests
[ "$heat" -gt 0 ] && run=all
mkdir -p output/phone
log="$(mktemp)"
"$ADB" logcat -c
"$ADB" logcat -v raw -s NightStack:I > "$log" &
logcat_pid=$!
trap 'kill "$logcat_pid" 2> /dev/null || true; rm -f "$log"' EXIT
"$ADB" shell am start -S -n "$PKG/.MainActivity" --es run "$run" --ei heat_seconds "$heat" > /dev/null

# Show the app's progress until it logs DONE.
shown=0
until grep -q '^DONE' "$log"; do
  sleep 2
  if ! "$ADB" shell pidof "$PKG" > /dev/null; then
    echo "The app stopped before finishing. Crash log:" >&2
    "$ADB" logcat -d -b crash | tail -40 >&2
    exit 1
  fi
  total=$(wc -l < "$log")
  if [ "$total" -gt "$shown" ]; then
    sed -n "$((shown + 1)),${total}p" "$log"
    shown=$total
  fi
done
sed -n "$((shown + 1)),\$p" "$log"

out="output/phone/$model-$(date +%Y%m%d-%H%M%S).json"
"$ADB" shell run-as "$PKG" cat files/latest-results.json > "$out"
echo "Results: $out"
