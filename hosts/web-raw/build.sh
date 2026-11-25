#!/usr/bin/env bash
# Builds the research variants into hosts/web-raw/pkg/<app>-<variant>/ and prints sizes.
#   <app>     counter | studio (studio-workspace demo)
#   <variant> raw: no wasm-bindgen; wasm exports memory + raw extern "C" fns; JS = nve_dom.js
#             wb : wasm-bindgen + nve-backend-web baseline (same app, same profile)
# Env: STRIP (default debuginfo, keeps target_features for wasm-bindgen), WASM_OPT=1 to run
#      wasm-opt -Oz, APPS (default "counter studio").
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target/wasm-boundary}"
export CARGO_PROFILE_WASM_RELEASE_STRIP="${STRIP:-debuginfo}"
OUT="$HERE/pkg"
MEASURE="$ROOT/docs/research/wasm-size/boundary/measure.sh"
WASM="$CARGO_TARGET_DIR/wasm32-unknown-unknown/wasm-release/nve_web_raw.wasm"
FEATS="--enable-bulk-memory --enable-sign-ext --enable-mutable-globals --enable-nontrapping-float-to-int --enable-multivalue --enable-reference-types"
build() { (cd "$ROOT" && cargo rustc --locked -q -p nve-web-raw --lib --crate-type cdylib --target wasm32-unknown-unknown --profile wasm-release "$@"); }
finish() { # <wasm>: strip custom sections, optional wasm-opt
  wasm-tools strip -a "$1" -o "$1"
  if [[ "${WASM_OPT:-0}" == 1 ]]; then wasm-opt -Oz $FEATS "$1" -o "$1"; fi
}
page() { printf '<!doctype html><meta charset="utf-8"><body style="margin:0;height:100vh"><div id="app" style="width:100vw;height:100vh"></div><script type="module">%s</script>\n' "$1"; }
for app in ${APPS:-counter studio}; do
  feat=""; [[ "$app" == studio ]] && feat="studio,"
  raw="$OUT/$app-raw" wb="$OUT/$app-wb"
  rm -rf "$raw" "$wb" && mkdir -p "$raw" "$wb"

  build ${feat:+--features "${feat%,}"}
  cp "$WASM" "$raw/nve_web_raw.wasm"
  finish "$raw/nve_web_raw.wasm"
  cp "$HERE/nve_dom.js" "$raw/"
  page 'import { mount } from "./nve_dom.js"; window.nve = await mount(fetch("./nve_web_raw.wasm"), document.getElementById("app")); window.nveReady = true;' > "$raw/index.html"

  build --features "${feat}wb"
  wasm-bindgen --target web --no-typescript --out-dir "$wb" "$WASM"
  finish "$wb/nve_web_raw_bg.wasm"
  page 'import init from "./nve_web_raw.js"; await init(); window.nveReady = true;' > "$wb/index.html"

  if [[ "${HYBRID:-0}" == 1 ]]; then
    hy="$OUT/$app-hybrid" && rm -rf "$hy" && mkdir -p "$hy"
    build --features "${feat}hybrid"
    wasm-bindgen --target web --no-typescript --out-dir "$hy" "$WASM"
    finish "$hy/nve_web_raw_bg.wasm"
    cp "$HERE/nve_dom.js" "$hy/"
    page 'import init from "./nve_web_raw.js"; import { mountExports } from "./nve_dom.js"; window.nve = mountExports(await init(), document.getElementById("app")); window.nveReady = true;' > "$hy/index.html"
    "$MEASURE" "$app hybrid (wasm-bindgen exports + nve_dom.js)" "$hy/nve_web_raw_bg.wasm" "$hy/nve_web_raw.js" "$hy/nve_dom.js"
  fi
  "$MEASURE" "$app raw (nve_dom.js)" "$raw/nve_web_raw.wasm" "$raw/nve_dom.js"
  "$MEASURE" "$app wb (wasm-bindgen+backend-web)" "$wb/nve_web_raw_bg.wasm" "$wb/nve_web_raw.js"
done
