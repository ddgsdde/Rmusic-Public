#!/usr/bin/env bash
set -euo pipefail

repo="$(cd "$(dirname "$0")/../.." && pwd)"
sdk="$1"
output="$2"
abis="$3"
ndk="${NDK_HOME:-$(find "$sdk/ndk" -mindepth 1 -maxdepth 1 -type d | sort | tail -n 1)}"
toolchain="$(find "$ndk/toolchains/llvm/prebuilt" -mindepth 1 -maxdepth 1 -type d | head -n 1)/bin"
if ! command -v cargo >/dev/null; then
  export PATH="$(dirname "$(rustup which cargo)"):$PATH"
fi

cd "$repo"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$repo/target}"
export CARGO_INCREMENTAL=0
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"

profile="${RMUSIC_RUST_PROFILE:-dev}"
bin_dir="$profile"
if [[ "$profile" == dev ]]; then bin_dir=debug; fi
IFS=',' read -r -a targets <<< "$abis"
for abi in "${targets[@]}"; do
  case "$abi" in
    arm64-v8a) target=aarch64-linux-android ;;
    x86_64) target=x86_64-linux-android ;;
    *) printf 'Unsupported Android ABI: %s\n' "$abi" >&2; exit 2 ;;
  esac
  normalized=${target//-/_}
  variable=$(printf '%s' "$normalized" | tr '[:lower:]' '[:upper:]')
  compiler="$toolchain/${target}26-clang"
  env "CARGO_TARGET_${variable}_LINKER=$compiler" "CC_${normalized}=$compiler" \
    "AR_${normalized}=$toolchain/llvm-ar" cargo build --locked --profile "$profile" -p rmusic-android-core --target "$target"
  mkdir -p "$output/$abi"
  "$toolchain/llvm-strip" -g -o "$output/$abi/librmusic_android_core.so" \
    "$CARGO_TARGET_DIR/$target/$bin_dir/librmusic_android_core.so"
done
