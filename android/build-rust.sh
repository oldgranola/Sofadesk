#!/usr/bin/env bash
# Builds the Rust core for Android phones and writes the Kotlin code that
# calls it. Run from anywhere; needs the Android NDK and cargo-ndk.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=android/app/build/generated/uniffi
PROFILE=${PROFILE:-release}
cargo ndk -t arm64-v8a -P 26 -o "$OUT/jniLibs" build -p sofadesk-mobile --lib --profile "$PROFILE"
cargo run -q -p sofadesk-mobile --bin uniffi-bindgen -- generate --no-format \
    --library "target/aarch64-linux-android/$PROFILE/libsofadesk_mobile.so" \
    --language kotlin --out-dir "$OUT/kotlin"
echo "Rust library and Kotlin bindings are in $OUT"
