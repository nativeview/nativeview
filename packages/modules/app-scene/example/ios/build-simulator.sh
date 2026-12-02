#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
EXAMPLE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$EXAMPLE_DIR/../../../.." && pwd)"

DEBUG=0
IOS_MIN_VERSION="17.0"
RUST_TARGET="aarch64-apple-ios-sim"

usage() {
  cat <<'EOF'
Usage: ./packages/modules/app-scene/example/ios/build-simulator.sh [--debug]

Cross-compiles libnve_app_scene_demo.{a,dylib} for aarch64-apple-ios-sim, links
libnve_runtime + hosts/ios-shell + NveAppSceneUiKit, assembles
ios/build/NveAppSceneDemo.app, ad-hoc signs it, and validates with plutil -lint.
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
OPT_FLAG="-O2"
if [[ "$DEBUG" -eq 1 ]]; then
  PROFILE_DIR="debug"
  CARGO_PROFILE_ARGS=()
  OPT_FLAG="-O0"
fi

if ! rustup target list --installed | grep -qx "$RUST_TARGET"; then
  echo "error: Rust target '$RUST_TARGET' is not installed. Run: rustup target add $RUST_TARGET" >&2
  exit 1
fi

BUILD_DIR="$SCRIPT_DIR/build"
OBJ_DIR="$BUILD_DIR/obj-$PROFILE_DIR"
APP_BUNDLE="$BUILD_DIR/NveAppSceneDemo.app"
APP_BIN="$APP_BUNDLE/NveAppSceneDemo"
mkdir -p "$OBJ_DIR" "$APP_BUNDLE"

EXAMPLE_TARGET_DIR="${CARGO_TARGET_DIR:-$EXAMPLE_DIR/target}"

echo "==> [1/4] Cross-compiling nve-example-app-scene-demo for $RUST_TARGET ($PROFILE_DIR)..."
cargo build --manifest-path "$EXAMPLE_DIR/Cargo.toml" --lib --target "$RUST_TARGET" "${CARGO_PROFILE_ARGS[@]}"

DEMO_STATIC="$EXAMPLE_TARGET_DIR/$RUST_TARGET/$PROFILE_DIR/libnve_app_scene_demo.a"
DEMO_DYLIB="$EXAMPLE_TARGET_DIR/$RUST_TARGET/$PROFILE_DIR/libnve_app_scene_demo.dylib"
if [[ ! -f "$DEMO_STATIC" ]]; then
  echo "error: expected staticlib not found at $DEMO_STATIC" >&2
  exit 1
fi
if [[ ! -f "$DEMO_DYLIB" ]]; then
  echo "error: expected cdylib not found at $DEMO_DYLIB" >&2
  exit 1
fi

echo "==> [2/4] Building libnve_runtime + compiling iOS Simulator host with NveAppSceneUiKit..."
(
  cd "$REPO_ROOT"
  cargo run --locked -q -p nve-cli -- codegen abi >/dev/null
  cargo rustc --locked -p nve-runtime --lib --crate-type staticlib --target "$RUST_TARGET" "${CARGO_PROFILE_ARGS[@]}"
)

RUNTIME_LIB="${CARGO_TARGET_DIR:-$REPO_ROOT/target}/$RUST_TARGET/$PROFILE_DIR/libnve_runtime.a"
if [[ ! -f "$RUNTIME_LIB" ]]; then
  echo "error: expected libnve_runtime.a not found at $RUNTIME_LIB" >&2
  exit 1
fi

CLANG=(xcrun --sdk iphonesimulator clang)
CLANGXX=(xcrun --sdk iphonesimulator clang++)
COMMON_FLAGS=(
  -target "arm64-apple-ios${IOS_MIN_VERSION}-simulator"
  "$OPT_FLAG"
  -g
  -Wall
  -Wextra
  -DNVE_ENABLE_OS_MODULES=1
  -I"$REPO_ROOT/packages/core/host-cxx/include"
  -I"$REPO_ROOT/packages/modules/canvas/cxx/include"
  -I"$REPO_ROOT/packages/modules/svg/cxx/include"
  -I"$REPO_ROOT/hosts/apple-common"
  -I"$REPO_ROOT/hosts/apple-common/Sources/NveAppleCore/include"
  -I"$REPO_ROOT/hosts/ios-shell"
)

SRC_FILES=(
  "$REPO_ROOT"/hosts/apple-common/Sources/NveAppleCore/*.m
  "$REPO_ROOT"/hosts/apple-common/*.mm
  "$REPO_ROOT/hosts/ios-shell/NveIosOsModules.mm"
  "$REPO_ROOT/hosts/ios-shell/RCTNveComponentView.mm"
  "$REPO_ROOT/hosts/ios-shell/main.mm"
)

shopt -s nullglob
for _mod in app-scene clipboard filesystem secure-store linking system-env haptics; do
  COMMON_FLAGS+=(
    -I"$REPO_ROOT/packages/modules/$_mod/cxx/include"
    -I"$REPO_ROOT/packages/modules/$_mod/apple"
  )
  for _core_inc in "$REPO_ROOT/packages/modules/$_mod/apple/Sources/"*Core/include; do
    COMMON_FLAGS+=(-I"$_core_inc")
  done
  SRC_FILES+=(
    "$REPO_ROOT/packages/modules/$_mod/apple/Sources/"*Core/*.m
    "$REPO_ROOT/packages/modules/$_mod/apple/"*.mm
  )
done
shopt -u nullglob

OBJ_FILES=()
for src in "${SRC_FILES[@]}"; do
  obj="$OBJ_DIR/$(printf '%s' "$src" | tr '/: ' '___').o"
  OBJ_FILES+=("$obj")
  if [[ ! -f "$obj" || "$src" -nt "$obj" ]]; then
    if [[ "$src" == *.m ]]; then
      "${CLANG[@]}" -std=c11 "${COMMON_FLAGS[@]}" -Werror -fobjc-arc -c "$src" -o "$obj"
    else
      "${CLANGXX[@]}" -std=c++20 "${COMMON_FLAGS[@]}" -fobjc-arc -c "$src" -o "$obj"
    fi
  fi
done

"${CLANGXX[@]}" \
  -std=c++20 \
  -fobjc-arc \
  -ObjC \
  -target "arm64-apple-ios${IOS_MIN_VERSION}-simulator" \
  "${OBJ_FILES[@]}" \
  "$RUNTIME_LIB" \
  -framework UIKit \
  -framework Foundation \
  -framework QuartzCore \
  -framework CoreGraphics \
  -framework CoreText \
  -framework ImageIO \
  -framework Security \
  -framework CoreFoundation \
  -framework UniformTypeIdentifiers \
  -framework UserNotifications \
  -liconv \
  -o "$APP_BIN"

echo "==> [3/4] Assembling & ad-hoc signing $APP_BUNDLE..."
cp -f "$SCRIPT_DIR/Info.plist" "$APP_BUNDLE/Info.plist"
cp -f "$DEMO_DYLIB" "$APP_BUNDLE/libnve_app.dylib"
chmod u+w "$APP_BUNDLE/libnve_app.dylib"
install_name_tool -id "@executable_path/libnve_app.dylib" "$APP_BUNDLE/libnve_app.dylib"
codesign --force --sign - "$APP_BUNDLE/libnve_app.dylib"
codesign --force --sign - "$APP_BUNDLE"

echo "==> [4/4] Validating Info.plist & signature..."
plutil -lint "$APP_BUNDLE/Info.plist"
codesign --verify --deep --strict "$APP_BUNDLE"
echo "==> Ready: $APP_BUNDLE (staticlib: $DEMO_STATIC)"
