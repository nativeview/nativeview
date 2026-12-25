#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../../../../.." && pwd)"
SRC="$ROOT_DIR/packages/modules/animated-icons/catalog/tools/render_signature_sheets.rs"
TMP_EXAMPLE="$ROOT_DIR/packages/modules/lottie/skia/examples/_verify_signature_sheets.rs"

cleanup() {
  rm -f "$TMP_EXAMPLE"
  rmdir "$ROOT_DIR/packages/modules/lottie/skia/examples" 2>/dev/null || true
}
trap cleanup EXIT

mkdir -p "$(dirname "$TMP_EXAMPLE")"
cp "$SRC" "$TMP_EXAMPLE"

cd "$ROOT_DIR"
heavy --short -- cargo run --locked -p nativeview-lottie-skia --example _verify_signature_sheets
