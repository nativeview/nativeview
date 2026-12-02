#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
EXAMPLE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
TARGET="wasm32-unknown-unknown"

DEBUG=0

usage() {
  cat <<'EOF'
Usage: ./packages/modules/app-scene/example/web/build-web.sh [--debug]

Compiles nve-example-app-scene-demo for wasm32-unknown-unknown (--features web),
runs wasm-bindgen, and emits:
  - web/dist/extension/ (MV3 manifest.json with wasm-unsafe-eval CSP + popup.html + popup.js + background.js + pkg/)
  - web/dist/pwa/       (index.html + pkg/)
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --debug) DEBUG=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "error: unknown option '$1'" >&2; usage >&2; exit 2 ;;
  esac
done

PROFILE_DIR="release"
CARGO_PROFILE_ARGS=(--release)
if [[ "$DEBUG" -eq 1 ]]; then
  PROFILE_DIR="debug"
  CARGO_PROFILE_ARGS=()
fi

if ! rustup target list --installed | grep -qx "$TARGET"; then
  echo "error: Rust target '$TARGET' is not installed. Run: rustup target add $TARGET" >&2
  exit 1
fi

if ! command -v wasm-bindgen >/dev/null 2>&1; then
  echo "error: wasm-bindgen is required to generate JS bindings. Install with: cargo install wasm-bindgen-cli --version 0.2.130" >&2
  exit 1
fi

EXAMPLE_TARGET_DIR="${CARGO_TARGET_DIR:-$EXAMPLE_DIR/target}"

echo "==> [1/3] Building nve-example-app-scene-demo for $TARGET ($PROFILE_DIR, --features web)..."
cargo build --manifest-path "$EXAMPLE_DIR/Cargo.toml" \
  --lib --no-default-features --features web \
  --target "$TARGET" "${CARGO_PROFILE_ARGS[@]}"

WASM_PATH="$EXAMPLE_TARGET_DIR/$TARGET/$PROFILE_DIR/nve_app_scene_demo.wasm"
if [[ ! -f "$WASM_PATH" ]]; then
  echo "error: expected wasm artifact not found at $WASM_PATH" >&2
  exit 1
fi

DIST_DIR="$SCRIPT_DIR/dist"
EXT_DIR="$DIST_DIR/extension"
PWA_DIR="$DIST_DIR/pwa"
PKG_STAGE="$DIST_DIR/.pkg-stage"

rm -rf "$EXT_DIR" "$PWA_DIR" "$PKG_STAGE"
mkdir -p "$EXT_DIR/pkg" "$PWA_DIR/pkg" "$PKG_STAGE"

echo "==> [2/3] Generating web bindings..."
wasm-bindgen --target web --out-dir "$PKG_STAGE" --no-typescript "$WASM_PATH"

echo "==> [3/3] Emitting MV3 extension & PWA bundles from nve.toml..."
python3 - "$EXAMPLE_DIR/nve.toml" "$EXT_DIR/manifest.json" <<'PY'
import json
import sys
import tomllib

nve_toml_path, out_json_path = sys.argv[1], sys.argv[2]
with open(nve_toml_path, "rb") as f:
    doc = tomllib.load(f)

section = doc.get("app_scene", {})
pkg_name = doc.get("package", {}).get("name", "NVE App Scene Demo")
manifest = {
    "manifest_version": 3,
    "name": section.get("extension_name") or pkg_name,
    "version": section.get("extension_version", "0.1.0"),
    "action": {
        "default_popup": section.get("extension_popup", "popup.html"),
    },
    "background": {
        "service_worker": section.get("extension_service_worker", "background.js"),
        "type": "module",
    },
    "content_security_policy": {
        "extension_pages": "script-src 'self' 'wasm-unsafe-eval'; object-src 'self'",
    },
}
with open(out_json_path, "w", encoding="utf-8") as out:
    json.dump(manifest, out, indent=2)
    out.write("\n")
PY

python3 -m json.tool "$EXT_DIR/manifest.json" >/dev/null

cp -R "$PKG_STAGE/." "$EXT_DIR/pkg/"
cp -f "$SCRIPT_DIR/popup.html" "$EXT_DIR/popup.html"
cp -f "$SCRIPT_DIR/popup.js" "$EXT_DIR/popup.js"
cp -f "$SCRIPT_DIR/background.js" "$EXT_DIR/background.js"

cp -R "$PKG_STAGE/." "$PWA_DIR/pkg/"
cp -f "$SCRIPT_DIR/index.html" "$PWA_DIR/index.html"
rm -rf "$PKG_STAGE"

echo "==> Ready:"
echo "    Extension (MV3): $EXT_DIR"
echo "    PWA:             $PWA_DIR"
