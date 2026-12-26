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
        find ios -name .build -prune -o -name '*.swift' -print0 | xargs -0 -n 1 swiftc -frontend -parse
        ;;
    *) echo "Usage: scripts/build_ios.sh [--libraries | --test | --engine]" >&2; exit 2 ;;
esac
