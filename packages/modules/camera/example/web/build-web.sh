#!/usr/bin/env bash
set -euo pipefail

export RUSTC_WRAPPER=""
export CARGO_INCREMENTAL=0

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
EXAMPLE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
TARGET="wasm32-unknown-unknown"

DEBUG=0

usage() {
  cat <<'EOF'
Usage: ./packages/modules/camera/example/web/build-web.sh [--debug]

Compiles nve-example-camera-demo for wasm32-unknown-unknown (--features web),
runs wasm-bindgen, and emits web/dist/ (index.html + pkg/).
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
  echo "error: wasm-bindgen is required. Install with: cargo install wasm-bindgen-cli --version 0.2.130" >&2
  exit 1
fi

EXAMPLE_TARGET_DIR="${CARGO_TARGET_DIR:-$EXAMPLE_DIR/target}"

echo "==> [1/3] Building nve-example-camera-demo for $TARGET ($PROFILE_DIR, --features web)..."
cargo build --manifest-path "$EXAMPLE_DIR/Cargo.toml" \
  --lib --no-default-features --features web \
  --target "$TARGET" "${CARGO_PROFILE_ARGS[@]}"

WASM_PATH="$EXAMPLE_TARGET_DIR/$TARGET/$PROFILE_DIR/nve_camera_demo.wasm"
if [[ ! -f "$WASM_PATH" ]]; then
  echo "error: expected wasm artifact not found at $WASM_PATH" >&2
  exit 1
fi

DIST_DIR="$SCRIPT_DIR/dist"
rm -rf "$DIST_DIR"
mkdir -p "$DIST_DIR/pkg"

echo "==> [2/3] Generating web bindings..."
wasm-bindgen --target web --out-dir "$DIST_DIR/pkg" --no-typescript "$WASM_PATH"

echo "==> [3/3] Copying index.html into $DIST_DIR..."
cp -f "$SCRIPT_DIR/index.html" "$DIST_DIR/index.html"

echo "==> Ready: $DIST_DIR"
echo "    Serve locally over localhost (required for getUserMedia):"
echo "    python3 -m http.server 8092 -d $DIST_DIR"
