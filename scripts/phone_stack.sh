#!/usr/bin/env bash
# Stacks JPEGs on a phone over adb, the same way the app does: installs the APK, copies the JPEGs
# into the app's stack-input folder, stacks them and copies the result back to output/phone/.
#
#   scripts/phone_stack.sh [--mode lighten|comet|mean] [--length FRAMES] [--format jpeg|tiff]
#                          [--no-install] [FILE ...]
#
# Without FILEs, the JPEGs already in the app's stack-input folder are stacked again. The result
# also stays in the phone's Pictures/NightStack. With more than one phone connected, choose one with
# ANDROID_SERIAL. Build the APK first: scripts/build_android.sh
set -euo pipefail
cd "$(dirname "$0")/.."

ADB="${ADB:-$HOME/Android/Sdk/platform-tools/adb}"
[ -x "$ADB" ] || ADB=adb
PKG=io.github.jingbiaomei.nightstack
APK=android/app/build/outputs/apk/debug/app-debug.apk

mode=lighten
length=30
format=jpeg
install=1
files=()
while [ $# -gt 0 ]; do
  case "$1" in
    --mode) mode="$2"; shift 2 ;;
    --length) length="$2"; shift 2 ;;
    --format) format="$2"; shift 2 ;;
    --no-install) install=0; shift ;;
    -h | --help) sed -n 2,11p "$0"; exit 0 ;;
    *) files+=("$1"); shift ;;
  esac
done

"$ADB" get-state > /dev/null
model="$("$ADB" shell getprop ro.product.model | tr -d '\r' | tr -c 'A-Za-z0-9_\n-' '_')"
echo "Phone: $model"
[ "$install" = 1 ] && "$ADB" install -r "$APK"

inbox="/sdcard/Android/data/$PKG/files/stack-input"
"$ADB" shell mkdir -p "$inbox"
if [ ${#files[@]} -gt 0 ]; then
  "$ADB" shell "rm -f '$inbox'/*"
  echo "Copying ${#files[@]} files to the phone..."
  for f in "${files[@]}"; do
    "$ADB" push -q "$f" "$inbox/" > /dev/null
  done
fi

"$ADB" shell input keyevent KEYCODE_WAKEUP || true
log="$(mktemp)"
"$ADB" logcat -c
"$ADB" logcat -v raw -s NightStack:I > "$log" &
logcat_pid=$!
trap 'kill "$logcat_pid" 2> /dev/null || true; rm -f "$log"' EXIT
"$ADB" shell am start -S -n "$PKG/.MainActivity" --es run stack --es mode "$mode" --ef length "$length" \
  --es format "$format" > /dev/null

shown=0
until grep -qE '^(DONE|FAILED)' "$log"; do
  sleep 2
  if ! "$ADB" shell pidof "$PKG" > /dev/null 2>&1; then
    if ! "$ADB" get-state > /dev/null 2>&1; then
      echo "The phone disconnected. Stacking carries on in the app; the result will be in Pictures/NightStack." >&2
      exit 1
    fi
    echo "The app stopped before finishing. Crash log:" >&2
    timeout 20 "$ADB" logcat -d -b crash | tail -40 >&2 || true
    exit 1
  fi
  total=$(wc -l < "$log")
  if [ "$total" -gt "$shown" ]; then
    sed -n "$((shown + 1)),${total}p" "$log"
    shown=$total
  fi
done
sed -n "$((shown + 1)),\$p" "$log"
grep -q '^FAILED' "$log" && exit 1

# DONE frames=... skipped=... seconds=... uri=... name=<file name, may contain spaces>
name="$(grep '^DONE' "$log" | head -1 | sed 's/.* name=//')"
mkdir -p output/phone
"$ADB" pull "/sdcard/Pictures/NightStack/$name" "output/phone/$model-$name" > /dev/null
echo "Result: output/phone/$model-$name (also on the phone in Pictures/NightStack)"
