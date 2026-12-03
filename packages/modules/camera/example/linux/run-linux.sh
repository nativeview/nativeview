#!/usr/bin/env bash
set -euo pipefail

export RUSTC_WRAPPER=""
export CARGO_INCREMENTAL=0

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
EXAMPLE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$EXAMPLE_DIR/../../../.." && pwd)"

DEBUG=0
SHELL_KIND="skia"
BUILD_ONLY=0
EXTRA_ARGS=()

usage() {
  cat <<'EOF'
Usage: ./packages/modules/camera/example/linux/run-linux.sh [--debug] [--shell skia|gtk|qt] [--build-only]

Builds libnve_camera_demo.so and the selected Linux host shell and launches it (unless --build-only).
--shell skia (default) is the full Linux camera runner (live preview + V4L2/PipeWire capture via
nve-camera-skia); --shell gtk and --shell qt pass -DNVE_ENABLE_CAMERA=ON via NveOsModules.cmake
for Direct-FFI camera control-plane builds.
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --debug) DEBUG=1; shift ;;
    --build-only) BUILD_ONLY=1; shift ;;
    --shell)
      [[ $# -ge 2 ]] || { echo "error: --shell requires gtk, qt, or skia" >&2; exit 2; }
      SHELL_KIND="$2"
      shift 2
      ;;
    --shell=*) SHELL_KIND="${1#--shell=}"; shift ;;
    -h|--help) usage; exit 0 ;;
    --) shift; EXTRA_ARGS+=("$@"); break ;;
    *) echo "error: unknown option '$1'" >&2; usage >&2; exit 2 ;;
  esac
done

case "$SHELL_KIND" in
  gtk|qt|skia) ;;
  *) echo "error: unsupported --shell '$SHELL_KIND' (expected gtk, qt, or skia)" >&2; exit 2 ;;
esac

PROFILE_DIR="release"
CARGO_PROFILE_ARGS=(--release)
CMAKE_BUILD_TYPE="Release"
if [[ "$DEBUG" -eq 1 ]]; then
  PROFILE_DIR="debug"
  CARGO_PROFILE_ARGS=()
  CMAKE_BUILD_TYPE="Debug"
fi

BUILD_DIR="$SCRIPT_DIR/build"
mkdir -p "$BUILD_DIR"

EXAMPLE_TARGET_DIR="${CARGO_TARGET_DIR:-$EXAMPLE_DIR/target}"

echo "==> [1/2] Building libnve_camera_demo.so ($PROFILE_DIR)..."
cargo build --manifest-path "$EXAMPLE_DIR/Cargo.toml" --lib "${CARGO_PROFILE_ARGS[@]}"

DEMO_SO="$EXAMPLE_TARGET_DIR/$PROFILE_DIR/libnve_camera_demo.so"
if [[ ! -f "$DEMO_SO" ]]; then
  echo "error: expected cdylib not found at $DEMO_SO" >&2
  exit 1
fi

CMAKE_GEN_ARGS=()
if command -v ninja >/dev/null 2>&1; then
  CMAKE_GEN_ARGS=(-G Ninja)
fi

case "$SHELL_KIND" in
  gtk)
    echo "==> [2/2] Generating ABI headers & building nve_gtk_shell (-DNVE_ENABLE_CAMERA=ON, $CMAKE_BUILD_TYPE)..."
    (cd "$REPO_ROOT" && cargo run --locked -q -p nve-cli -- codegen abi)
    CMAKE_BUILD="$BUILD_DIR/cmake-gtk"
    cmake -S "$REPO_ROOT/hosts/gtk-shell" -B "$CMAKE_BUILD" "${CMAKE_GEN_ARGS[@]}" \
      -DCMAKE_BUILD_TYPE="$CMAKE_BUILD_TYPE" \
      -DNVE_ENABLE_CAMERA=ON
    cmake --build "$CMAKE_BUILD" --target nve_gtk_shell
    SHELL_BIN="$CMAKE_BUILD/nve_gtk_shell"
    ;;
  qt)
    echo "==> [2/2] Generating ABI headers & building nve_qt_shell (-DNVE_ENABLE_CAMERA=ON, $CMAKE_BUILD_TYPE)..."
    (cd "$REPO_ROOT" && cargo run --locked -q -p nve-cli -- codegen abi)
    CMAKE_BUILD="$BUILD_DIR/cmake-qt"
    cmake -S "$REPO_ROOT/hosts/qt-shell" -B "$CMAKE_BUILD" "${CMAKE_GEN_ARGS[@]}" \
      -DCMAKE_BUILD_TYPE="$CMAKE_BUILD_TYPE" \
      -DNVE_ENABLE_CAMERA=ON
    cmake --build "$CMAKE_BUILD" --target nve_qt_shell
    SHELL_BIN="$CMAKE_BUILD/nve_qt_shell"
    ;;
  skia)
    echo "==> [2/2] Building nve-skia-shell ($PROFILE_DIR)..."
    (cd "$REPO_ROOT" && cargo build --locked -p nve-skia-shell "${CARGO_PROFILE_ARGS[@]}")
    SHELL_BIN="${CARGO_TARGET_DIR:-$REPO_ROOT/target}/$PROFILE_DIR/nve-skia-shell"
    ;;
esac

if [[ ! -x "$SHELL_BIN" ]]; then
  echo "error: expected shell binary not found at $SHELL_BIN" >&2
  exit 1
fi

if [[ "$BUILD_ONLY" -eq 1 ]]; then
  echo "==> Built: $SHELL_BIN (dylib: $DEMO_SO)"
  exit 0
fi

exec "$SHELL_BIN" --dylib "$DEMO_SO" "${EXTRA_ARGS[@]}"
