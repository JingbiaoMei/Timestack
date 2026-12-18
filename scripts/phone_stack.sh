#!/usr/bin/env bash
# Stacks JPEGs on a phone over adb, the same way the app does: installs the APK, copies the JPEGs
# into the app's stack-input folder, stacks them and copies the results back to output/phone/.
#
#   scripts/phone_stack.sh [--mode lighten|comet|mean] [--length FRAMES] [--format jpeg|tiff]
#                          [--video 4k|hd] [--fps N] [--no-install] [--no-pull] [FILE ...]
#
# Without FILEs, the JPEGs already in the app's stack-input folder are stacked again. The results
# also stay on the phone, in Pictures/NightStack (and Movies/NightStack for --video). With more than
# one phone connected, choose one with ANDROID_SERIAL. --no-pull leaves the results on the phone only,
# which helps over a slow wireless connection. Build the APK first: scripts/build_android.sh
set -euo pipefail
cd "$(dirname "$0")/.."

ADB="${ADB:-$HOME/Android/Sdk/platform-tools/adb}"
[ -x "$ADB" ] || ADB=adb
PKG=io.github.jingbiaomei.nightstack
APK=android/app/build/outputs/apk/debug/app-debug.apk

mode=lighten
length=30
format=jpeg
video=
fps=30
install=1
pull=1
files=()
while [ $# -gt 0 ]; do
  case "$1" in
    --mode) mode="$2"; shift 2 ;;
    --length) length="$2"; shift 2 ;;
    --format) format="$2"; shift 2 ;;
    --video) video="$2"; shift 2 ;;
    --fps) fps="$2"; shift 2 ;;
    --no-install) install=0; shift ;;
    --no-pull) pull=0; shift ;;
    -h | --help) sed -n 2,12p "$0"; exit 0 ;;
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
  --es format "$format" ${video:+--es video "$video" --ei fps "$fps"} > /dev/null

shown=0
until grep -qE '^(DONE|FAILED)' "$log"; do
  sleep 2
  if ! "$ADB" shell pidof "$PKG" > /dev/null 2>&1; then
    if ! "$ADB" get-state > /dev/null 2>&1; then
      echo "The phone disconnected. Stacking carries on in the app; the results will be in Pictures/NightStack (and Movies/NightStack)." >&2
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

# One line per file saved: SAVED <folder>/NightStack/<file name, may contain spaces>
mkdir -p output/phone
grep '^SAVED ' "$log" | sed 's/^SAVED //' | while IFS= read -r saved; do
  name="${saved##*/}"
  if [ "$pull" = 0 ]; then
    echo "Result: on the phone in $saved"
    continue
  fi
  "$ADB" pull "/sdcard/$saved" "output/phone/$model-$name" < /dev/null > /dev/null
  echo "Result: output/phone/$model-$name (also on the phone in ${saved%/*})"
done
