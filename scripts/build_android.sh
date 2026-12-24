#!/usr/bin/env bash
# Builds the app: the Rust engine for 64-bit ARM (through Gradle and cargo-ndk), then the APK.
#
#   scripts/build_android.sh [debug|release]      (default: debug)
#
# A release build is shrunk, signed with the release key and copied to output/YYYYMMDD-release/.
# Without the key it is left unsigned, which phones refuse to install.
#
# Environment (all optional):
#   ANDROID_HOME      Android SDK            (default: ~/Android/Sdk)
#   JAVA_HOME         JDK 17 or newer        (default: the JDK 21 in ~/.local/opt, else the system one)
#   CARGO_TARGET_DIR  Rust build folder      (default: target/ in the repository)
#   TIMESTACK_SIGNING the release key's properties (default: .api_keys/release-signing.properties)
#   https_proxy       passed on to Gradle as Java proxy settings, if set
set -euo pipefail
cd "$(dirname "$0")/.."

variant="${1:-debug}"
case "$variant" in debug | release) ;; *) echo "usage: $0 [debug|release]" >&2; exit 2 ;; esac

export ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
if [ -z "${JAVA_HOME:-}" ]; then
  jdk="$(ls -d "$HOME"/.local/opt/jdk-21* 2>/dev/null | head -1 || true)"
  [ -n "$jdk" ] && export JAVA_HOME="$jdk"
fi
export PATH="$HOME/.cargo/bin:$PATH"

# Java ignores https_proxy; on networks that need a proxy, hand it to Gradle.
gradle_args=(--console=plain)
proxy="${https_proxy:-${HTTPS_PROXY:-}}"
if [[ "$proxy" =~ ^https?://([^/@]*@)?([^:/]+):([0-9]+) ]]; then
  for scheme in http https; do
    gradle_args+=("-D$scheme.proxyHost=${BASH_REMATCH[2]}" "-D$scheme.proxyPort=${BASH_REMATCH[3]}")
  done
  gradle_args+=("-Dhttp.nonProxyHosts=localhost|127.*|[::1]")
fi

(cd android && ./gradlew "${gradle_args[@]}" "assemble${variant^}")
ls -l android/app/build/outputs/apk/"$variant"/*.apk

if [ "$variant" = release ]; then
  signed=android/app/build/outputs/apk/release/app-release.apk
  if [ ! -f "$signed" ]; then
    echo "No release key, so the APK is unsigned (see docs/20261224-building.md)." >&2
    exit 1
  fi
  version="$(sed -n 's/.*versionName = "\(.*\)".*/\1/p' android/app/build.gradle.kts)"
  tools="$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -1)"
  certificate="$("$tools/apksigner" verify --min-sdk-version 31 --print-certs "$signed")"
  if [[ "$certificate" == *"CN=Android Debug"* ]]; then
    echo "Signed with the debug key, not a release key." >&2
    exit 1
  fi
  out="output/$(date +%Y%m%d)-release"
  mkdir -p "$out"
  cp "$signed" "$out/timestack-$version.apk"
  echo "Release: $out/timestack-$version.apk"
fi
