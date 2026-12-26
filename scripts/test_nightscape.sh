#!/usr/bin/env bash
# The Android nightscape bridge on a computer. Needs JDK 17+ (JAVA_HOME or on PATH).
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release --locked -p timestack-jni
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
"${JAVA_HOME:+$JAVA_HOME/bin/}javac" -d "$work" android/native/tests/NightscapeTest.java
"${JAVA_HOME:+$JAVA_HOME/bin/}java" -ea -Djava.awt.headless=true -Djava.library.path="${CARGO_TARGET_DIR:-target}/release" \
    -cp "$work" io.github.jingbiaomei.timestack.NightscapeTest "$work"
