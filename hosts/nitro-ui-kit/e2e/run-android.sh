#!/usr/bin/env bash
# Live Android Emulator E2E runner for `hosts/nitro-ui-kit` (`@nativeview/nitro-ui`).
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
# shellcheck source=scripts/lib/android-emu-e2e.sh
source "$REPO_ROOT/scripts/lib/android-emu-e2e.sh"

KIT_DIR="$REPO_ROOT/hosts/nitro-ui-kit"
CARGO_TARGET_ROOT="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
PKG_DIR="$CARGO_TARGET_ROOT/embed-card-nitro-ui-pkg"
SKIP_BUILD=0

while [ $# -gt 0 ]; do
  case "$1" in
    --skip-build) SKIP_BUILD=1; shift ;;
    --pkg-dir) PKG_DIR="$2"; shift 2 ;;
    -h|--help) echo "usage: $0 [--skip-build] [--pkg-dir <path>]"; exit 0 ;;
    *) echo "error: unknown option '$1'" >&2; exit 2 ;;
  esac
done

if [ "$SKIP_BUILD" -eq 0 ]; then
  RUSTC_WRAPPER='' CARGO_INCREMENTAL=0 \
    cargo run --locked -p nativeview-cli -- build --kit nitro-ui --platforms android-arm64
  RUSTC_WRAPPER='' CARGO_INCREMENTAL=0 \
    cargo run --locked -p nativeview-cli -- build "$REPO_ROOT/examples/embed-card" \
      --target nitro-ui-pkg --platforms android-arm64 --out "$PKG_DIR"
fi

nv_android_kit_e2e_run \
  "$REPO_ROOT" \
  "NitroUI" \
  "io.github.nativeview.nitroui.e2e" \
  "$KIT_DIR/android/nv-host/java" \
  "$KIT_DIR/android/src/main/jniLibs" \
  "$PKG_DIR/android/src/main/jniLibs/arm64-v8a/libembed_card.so"
