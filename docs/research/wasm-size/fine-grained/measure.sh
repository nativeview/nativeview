#!/usr/bin/env bash
# Builds a raw-boundary cdylib (no wasm-bindgen) and prints shipped sizes: wasm + nve_dom.js.
# Usage: measure.sh <package> <lib_name> [stable|nightly] [extra cargo args...]
#   stable : stable rustc, profile wasm-release (opt-level z, fat LTO, panic=abort)
#   nightly: + the hosts/web-shell/build.sh flags (-Zbuild-std optimize_for_size,
#            -Cpanic=immediate-abort, -Zfmt-debug=shallow, -Zlocation-detail=none) and its
#            brotli-tuned wasm-opt pass list
# Every variant strips custom sections; the loader is measured raw and terser-minified.
# Output: $OUT_DIR (default: a mktemp dir) gets <lib>.wasm + nve_dom.js + index.html.
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../../../.." && pwd)"
pkg=$1; lib=$2; mode=${3:-stable}; shift 3 || shift $#
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target/wasm-fg}"
export CARGO_PROFILE_WASM_RELEASE_STRIP=debuginfo
TOOLCHAIN="${NVE_WASM_TOOLCHAIN:-nightly-2026-10-20}"
OUT="${OUT_DIR:-$(mktemp -d)}"
mkdir -p "$OUT"
cd "$ROOT"
if [[ $mode == nightly ]]; then
  CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS="-Zunstable-options -Cpanic=immediate-abort -Zfmt-debug=shallow -Zlocation-detail=none" \
    cargo "+$TOOLCHAIN" rustc --locked -q -p "$pkg" --lib --crate-type cdylib --target wasm32-unknown-unknown \
    --profile wasm-release -Zbuild-std=std,panic_abort -Zbuild-std-features=optimize_for_size "$@"
else
  cargo rustc --locked -q -p "$pkg" --lib --crate-type cdylib --target wasm32-unknown-unknown --profile wasm-release "$@"
fi
w="$OUT/$lib.wasm"
wasm-tools strip -a "$CARGO_TARGET_DIR/wasm32-unknown-unknown/wasm-release/$lib.wasm" -o "$w"
if [[ $mode == nightly ]]; then
  # Same pass list as hosts/web-shell/build.sh step 4 (brotli-positive passes only).
  wasm-opt --strip-debug --strip-producers --strip-target-features --duplicate-function-elimination \
    --remove-unused-module-elements --vacuum --merge-blocks --dce --remove-unused-brs \
    --optimize-instructions --precompute --reorder-locals --converge \
    --enable-bulk-memory --enable-sign-ext --enable-nontrapping-float-to-int --enable-mutable-globals \
    --enable-multivalue --enable-reference-types "$w" -o "$w.o" && mv "$w.o" "$w"
else
  # Re-encode wasm-ld's padded LEB128 relocations only (no optimisation passes).
  wasm-opt --enable-bulk-memory --enable-sign-ext --enable-nontrapping-float-to-int --enable-mutable-globals \
    --enable-multivalue --enable-reference-types "$w" -o "$w.o" && mv "$w.o" "$w"
fi
cp "$HERE/nve_dom.js" "$OUT/nve_dom.js"
npx -y terser@5 "$OUT/nve_dom.js" --module --compress passes=3 --mangle --toplevel -o "$OUT/nve_dom.min.js" 2>/dev/null
printf '<!doctype html><meta charset="utf-8"><body style="margin:0;height:100vh"><div id="app" style="width:100vw;height:100vh"></div><script type="module">import { mount } from "./nve_dom.min.js"; window.nve = await mount(fetch("./%s.wasm"), document.getElementById("app")); window.nveReady = true;</script>\n' "$lib" > "$OUT/index.html"
sz() { wc -c < "$1" | tr -d ' '; }
gz() { gzip -9 -c "$1" | wc -c | tr -d ' '; }
br() { brotli -q 11 -c "$1" | wc -c | tr -d ' '; }
imports=$(wasm-tools print "$w" | grep -c '(import ' || true)
printf '%-28s %-7s wasm %7d raw %6d gz %6d br | imports %d | nve_dom.min.js %5d raw %5d br | total_br %6d\n' \
  "$pkg" "$mode" "$(sz "$w")" "$(gz "$w")" "$(br "$w")" "$imports" "$(sz "$OUT/nve_dom.min.js")" "$(br "$OUT/nve_dom.min.js")" \
  $(( $(br "$w") + $(br "$OUT/nve_dom.min.js") ))
echo "  out=$OUT"
