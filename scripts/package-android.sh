#!/usr/bin/env bash
set -euo pipefail
umask 077
store=$(mktemp "$RUNNER_TEMP/rmusic-XXXXXX")
trap 'rm -f "$store"' EXIT
printf '%s' "$ANDROID_KEYSTORE" | base64 --decode > "$store"
unset ANDROID_KEYSTORE
tools="$ANDROID_HOME/build-tools/36.0.0"
mkdir -p dist
apk="dist/rmusic-android.apk"
"$tools/zipalign" -P 16 -f 4 android/app/build/outputs/apk/release/app-release-unsigned.apk "$RUNNER_TEMP/unsigned.apk"
"$tools/apksigner" sign --ks "$store" --ks-key-alias rmusic --ks-pass env:ANDROID_PASSWORD --key-pass env:ANDROID_PASSWORD --out "$apk" "$RUNNER_TEMP/unsigned.apk"
"$tools/apksigner" verify --verbose --print-certs "$apk" > "$RUNNER_TEMP/certs.txt"
expected=$(cut -d= -f2 android/signing-fingerprint.txt | tr -d ':' | tr A-F a-f)
grep -Fqi "certificate SHA-256 digest: $expected" "$RUNNER_TEMP/certs.txt"
rm -f "$apk.idsig"
