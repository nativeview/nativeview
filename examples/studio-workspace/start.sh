#!/usr/bin/env bash
# Launch all locally available NV hosts side-by-side in parallel.
# Usage:
#   ./examples/studio-workspace/start.sh                 # launches studio-workspace on all hosts
#   ./examples/studio-workspace/start.sh --kitchen-sink  # launches kitchen-sink example instead
#   ./examples/studio-workspace/start.sh --no-web        # skip web WASM dev server
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT_DIR"

APP_PKG="nativeview-studio-workspace"
APP_LIB="nativeview_studio_workspace"
WEB_APP="studio"
START_WEB=1
WEB_PORT="${NV_WEB_PORT:-8080}"

for arg in "$@"; do
  case "$arg" in
    --kitchen-sink)
      APP_PKG="nativeview-example-kitchen-sink"
      APP_LIB="nativeview_example_kitchen_sink"
      WEB_APP="kitchen-sink"
      ;;
    --studio)
      APP_PKG="nativeview-studio-workspace"
      APP_LIB="nativeview_studio_workspace"
      WEB_APP="studio"
      ;;
    --no-web)
      START_WEB=0
      ;;
    -h|--help)
      echo "Usage: $0 [--studio|--kitchen-sink] [--no-web]"
      exit 0
      ;;
    *)
      echo "Unknown option: $arg" >&2
      exit 2
      ;;
  esac
done

case "$(uname -s)" in
  Darwin) DYLIB_PATH="$ROOT_DIR/target/debug/lib${APP_LIB}.dylib" ;;
  Linux)  DYLIB_PATH="$ROOT_DIR/target/debug/lib${APP_LIB}.so" ;;
  *)      DYLIB_PATH="$ROOT_DIR/target/debug/${APP_LIB}.dll" ;;
esac

echo "==> Building $APP_PKG cdylib + Skia desktop shell..."
cargo build -p "$APP_PKG"
cargo build -p nativeview-skia-shell

PIDS=()
cleanup() {
  echo ""
  echo "==> Stopping all launched NV hosts..."
  for pid in "${PIDS[@]:-}"; do
    kill "$pid" 2>/dev/null || true
  done
  wait 2>/dev/null || true
}
trap cleanup INT TERM EXIT

launch() {
  local label="$1"
  shift
  echo "==> Starting [$label]: $*"
  "$@" &
  PIDS+=("$!")
}

# 1. Native macOS AppKit host
if [[ "$(uname -s)" == "Darwin" ]]; then
  if [[ ! -x "$ROOT_DIR/hosts/macos-shell/build/nv_macos_shell" ]]; then
    echo "==> Building hosts/macos-shell..."
    cmake -S hosts/macos-shell -B hosts/macos-shell/build -G Ninja
    cmake --build hosts/macos-shell/build --target nv_macos_shell
  fi
  launch "macOS AppKit" "$ROOT_DIR/hosts/macos-shell/build/nv_macos_shell" --dylib "$DYLIB_PATH"
fi

# 2. Native Qt 6 host (when Qt6 is installed)
if command -v qmake6 >/dev/null 2>&1 || pkg-config --exists Qt6Widgets 2>/dev/null; then
  if [[ ! -x "$ROOT_DIR/hosts/qt-shell/build/nv_qt_shell" ]]; then
    echo "==> Building hosts/qt-shell..."
    cmake -S hosts/qt-shell -B hosts/qt-shell/build -G Ninja
    cmake --build hosts/qt-shell/build --target nv_qt_shell
  fi
  launch "Qt 6" "$ROOT_DIR/hosts/qt-shell/build/nv_qt_shell" --dylib "$DYLIB_PATH" --width 960 --height 640
else
  echo "==> Skipping [Qt 6] (Qt6 not installed)"
fi

# 3. Native GTK4 host (when gtk4 is installed)
if pkg-config --exists gtk4 2>/dev/null; then
  if [[ ! -x "$ROOT_DIR/hosts/gtk-shell/build/nv_gtk_shell" ]]; then
    echo "==> Building hosts/gtk-shell..."
    cmake -S hosts/gtk-shell -B hosts/gtk-shell/build -G Ninja
    cmake --build hosts/gtk-shell/build --target nv_gtk_shell
  fi
  launch "GTK4" "$ROOT_DIR/hosts/gtk-shell/build/nv_gtk_shell" --dylib "$DYLIB_PATH" --width 960 --height 640
else
  echo "==> Skipping [GTK4] (gtk4 not installed via pkg-config)"
fi

# 4. Cross-platform Skia / winit Desktop Shell
launch "Skia Desktop" "$ROOT_DIR/target/debug/nativeview-skia-shell" "$DYLIB_PATH" --no-ws

# 5. Web WASM host
if [[ "$START_WEB" -eq 1 ]]; then
  if [[ ! -f "$ROOT_DIR/hosts/web-shell/pkg/${WEB_APP}/manifest.json" ]]; then
    echo "==> Building hosts/web-shell WASM bundle..."
    "$ROOT_DIR/hosts/web-shell/build.sh"
  fi
  launch "Web WASM (http://0.0.0.0:${WEB_PORT}/?app=${WEB_APP})" \
    cargo run --locked -q -p nativeview-cli -- serve "$ROOT_DIR/hosts/web-shell" --port "$WEB_PORT" --bind 0.0.0.0
fi

# 6. Optional mobile simulators
if [[ "${NV_START_IOS:-1}" == "1" ]] && xcrun --sdk iphonesimulator --show-sdk-path >/dev/null 2>&1; then
  launch "iOS Simulator" cargo run --locked -p nativeview-cli -- run -p "$APP_PKG" -t ios-sim
fi
if [[ "${NV_START_ANDROID:-1}" == "1" ]]; then
  ADB_BIN="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Library/Android/sdk}}/platform-tools/adb"
  if [[ ! -x "$ADB_BIN" ]]; then
    ADB_BIN="$(command -v adb || true)"
  fi
  if [[ -n "$ADB_BIN" && -x "$ADB_BIN" ]] && "$ADB_BIN" devices 2>/dev/null | awk 'NR>1 && $2=="device" {found=1} END {exit !found}'; then
    launch "Android Emulator" cargo run --locked -p nativeview-cli -- run -p "$APP_PKG" -t android
  else
    echo "==> Skipping [Android Emulator] (no online adb device detected)"
  fi
fi

echo ""
echo "All ${#PIDS[@]} hosts running! Press Ctrl-C to stop them all."
wait
