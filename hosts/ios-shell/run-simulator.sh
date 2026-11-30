#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"

APP_PKG="nve-studio-workspace"
BUILD_ONLY=0
HEADLESS=0
RELEASE=0
ENABLE_OS_MODULES="${NVE_ENABLE_OS_MODULES:-1}"
ENABLE_NATIVE_VIEWS="${NVE_ENABLE_NATIVE_VIEWS:-0}"
ENABLE_CAMERA="${NVE_ENABLE_CAMERA:-0}"
DEVICE_QUERY=""
SCREENSHOT_PATH=""
BUNDLE_ID="dev.nve.ios-shell"
IOS_MIN_VERSION="17.0"
RUST_TARGET="aarch64-apple-ios-sim"

usage() {
  cat <<'EOF'
Usage: ./hosts/ios-shell/run-simulator.sh [app-crate] [options]

Builds a standalone zero-Xcode-project iOS Simulator .app bundle embedding any
NVE Rust cdylib crate (default: nve-studio-workspace), then installs and
launches it in the iOS Simulator.

Positional arguments:
  app-crate               Cargo package name (e.g. nve-studio-workspace,
                          nve-example-kitchen-sink). Defaults to nve-studio-workspace.

Options:
  --build-only            Build and sign hosts/ios-shell/build/NveIosShell.app
                          without booting, installing, or launching Simulator.
  --headless              Do not open the Simulator GUI app when launching.
  --device <udid-or-name> Target a specific iOS Simulator UDID or device name.
  --screenshot <out.png>  Wait ~2s after launch and capture a Simulator PNG.
  --release               Build the Rust crate in release profile.
  --enable-native-views   Opt-in native blur, AVPlayer video, and WKWebView adapters
                          (or set NVE_ENABLE_NATIVE_VIEWS=1).
  --enable-camera         Opt-in VisionCamera bridge adapter
                          (or set NVE_ENABLE_CAMERA=1).
  -h, --help              Show this help message.
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --build-only)
      BUILD_ONLY=1
      shift
      ;;
    --headless)
      HEADLESS=1
      shift
      ;;
    --release)
      RELEASE=1
      shift
      ;;
    --enable-native-views)
      ENABLE_NATIVE_VIEWS=1
      shift
      ;;
    --enable-camera)
      ENABLE_CAMERA=1
      shift
      ;;
    --device)
      [[ $# -ge 2 ]] || { echo "error: --device requires an argument" >&2; exit 2; }
      DEVICE_QUERY="$2"
      shift 2
      ;;
    --screenshot)
      [[ $# -ge 2 ]] || { echo "error: --screenshot requires an argument" >&2; exit 2; }
      SCREENSHOT_PATH="$2"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    -*)
      echo "error: unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
    *)
      APP_PKG="$1"
      shift
      ;;
  esac
done

APP_LIB="${APP_PKG//-/_}"
PROFILE_DIR="debug"
CARGO_PROFILE_ARGS=()
OPT_FLAG="-O0"
if [[ "$RELEASE" -eq 1 ]]; then
  PROFILE_DIR="release"
  CARGO_PROFILE_ARGS+=(--release)
  OPT_FLAG="-O2"
fi

BUILD_DIR="$SCRIPT_DIR/build"
OBJ_DIR="$BUILD_DIR/obj"
APP_BUNDLE="$BUILD_DIR/NveIosShell.app"
APP_BIN="$APP_BUNDLE/NveIosShell"

mkdir -p "$OBJ_DIR" "$APP_BUNDLE"

echo "==> [1/4] Building Rust crate '$APP_PKG' for $RUST_TARGET ($PROFILE_DIR)..."
if ! rustup target list --installed | grep -qx "$RUST_TARGET"; then
  echo "error: Rust target '$RUST_TARGET' is not installed. Run: rustup target add $RUST_TARGET" >&2
  exit 1
fi

(
  cd "$REPO_ROOT"
  cargo build -p "$APP_PKG" --lib --target "$RUST_TARGET" "${CARGO_PROFILE_ARGS[@]}"
)

CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
RUST_DYLIB="$CARGO_TARGET_DIR/$RUST_TARGET/$PROFILE_DIR/lib${APP_LIB}.dylib"
if [[ ! -f "$RUST_DYLIB" ]]; then
  echo "error: expected Rust cdylib not found at $RUST_DYLIB" >&2
  exit 1
fi

echo "==> [2/4] Building libnve_runtime + compiling the iOS Simulator host binary..."
(
  cd "$REPO_ROOT"
  cargo run --locked -q -p nve-cli -- codegen abi >/dev/null
  cargo rustc --locked -p nve-runtime --lib --crate-type staticlib --target "$RUST_TARGET" "${CARGO_PROFILE_ARGS[@]}"
)
RUNTIME_LIB="$CARGO_TARGET_DIR/$RUST_TARGET/$PROFILE_DIR/libnve_runtime.a"
if [[ ! -f "$RUNTIME_LIB" ]]; then
  echo "error: expected libnve_runtime staticlib not found at $RUNTIME_LIB" >&2
  exit 1
fi

CLANGXX=(xcrun --sdk iphonesimulator clang++)
COMMON_FLAGS=(
  -std=c++20
  -target "arm64-apple-ios${IOS_MIN_VERSION}-simulator"
  "$OPT_FLAG"
  -g
  -Wall
  -Wextra
  -I"$REPO_ROOT/packages/core/host-cxx/include"
  -I"$REPO_ROOT/packages/modules/canvas/cxx/include"
  -I"$REPO_ROOT/packages/modules/svg/cxx/include"
  -I"$REPO_ROOT/hosts/apple-common"
  -I"$REPO_ROOT/hosts/ios-shell"
)

HEADER_DEPS=(
  "$REPO_ROOT"/packages/core/host-cxx/include/nve/generated/*.h
  "$REPO_ROOT"/packages/core/host-cxx/include/nve/host/*.h
  "$REPO_ROOT"/packages/core/host-cxx/include/nve/host/*.hpp
  "$REPO_ROOT"/packages/modules/canvas/cxx/include/nve/canvas/*.h
  "$REPO_ROOT"/packages/modules/canvas/cxx/include/nve/canvas/*.hpp
  "$REPO_ROOT"/packages/modules/svg/cxx/include/nve/svg/*.h
  "$REPO_ROOT"/packages/modules/svg/cxx/include/nve/svg/*.hpp
  "$REPO_ROOT"/hosts/apple-common/*.h
  "$REPO_ROOT"/hosts/apple-common/*.hpp
  "$REPO_ROOT/hosts/ios-shell/RCTNveComponentView.h"
)

SRC_FILES=(
  "$REPO_ROOT"/hosts/apple-common/*.mm
  "$REPO_ROOT/hosts/ios-shell/NveIosOsModules.mm"
  "$REPO_ROOT/hosts/ios-shell/RCTNveComponentView.mm"
  "$REPO_ROOT/hosts/ios-shell/main.mm"
)
EXTRA_FRAMEWORKS=()

if [[ "$ENABLE_OS_MODULES" -eq 1 ]]; then
  COMMON_FLAGS+=(
    -DNVE_ENABLE_OS_MODULES=1
    -I"$REPO_ROOT/packages/modules/clipboard/cxx/include"
    -I"$REPO_ROOT/packages/modules/clipboard/cxx/apple"
    -I"$REPO_ROOT/packages/modules/filesystem/cxx/include"
    -I"$REPO_ROOT/packages/modules/filesystem/cxx/apple"
    -I"$REPO_ROOT/packages/modules/secure-store/cxx/include"
    -I"$REPO_ROOT/packages/modules/secure-store/cxx/apple"
    -I"$REPO_ROOT/packages/modules/linking/cxx/include"
    -I"$REPO_ROOT/packages/modules/linking/cxx/apple"
    -I"$REPO_ROOT/packages/modules/system-env/cxx/include"
    -I"$REPO_ROOT/packages/modules/system-env/cxx/apple"
    -I"$REPO_ROOT/packages/modules/haptics/cxx/include"
    -I"$REPO_ROOT/packages/modules/haptics/cxx/apple"
  )
  HEADER_DEPS+=(
    "$REPO_ROOT"/packages/modules/clipboard/cxx/apple/*.h
    "$REPO_ROOT"/packages/modules/filesystem/cxx/apple/*.h
    "$REPO_ROOT"/packages/modules/secure-store/cxx/apple/*.h
    "$REPO_ROOT"/packages/modules/linking/cxx/apple/*.h
    "$REPO_ROOT"/packages/modules/system-env/cxx/apple/*.h
    "$REPO_ROOT"/packages/modules/haptics/cxx/apple/*.h
    "$REPO_ROOT/hosts/ios-shell/NveIosOsModules.h"
  )
  SRC_FILES+=(
    "$REPO_ROOT/packages/modules/clipboard/cxx/apple/NveClipboardApple.mm"
    "$REPO_ROOT/packages/modules/filesystem/cxx/apple/NveFilesystemApple.mm"
    "$REPO_ROOT/packages/modules/secure-store/cxx/apple/NveSecureStoreApple.mm"
    "$REPO_ROOT/packages/modules/linking/cxx/apple/NveLinkingApple.mm"
    "$REPO_ROOT/packages/modules/system-env/cxx/apple/NveSystemEnvApple.mm"
    "$REPO_ROOT/packages/modules/haptics/cxx/apple/NveHapticsApple.mm"
  )
  EXTRA_FRAMEWORKS+=(
    -framework Security
    -framework UniformTypeIdentifiers
  )
fi

if [[ "$ENABLE_NATIVE_VIEWS" -eq 1 ]]; then
  COMMON_FLAGS+=(
    -DNVE_ENABLE_NATIVE_VIEWS=1
    -I"$REPO_ROOT/packages/modules/blur/cxx/include"
    -I"$REPO_ROOT/packages/modules/blur/apple"
    -I"$REPO_ROOT/packages/modules/video/cxx/include"
    -I"$REPO_ROOT/packages/modules/video/apple"
    -I"$REPO_ROOT/packages/modules/webview/cxx/include"
    -I"$REPO_ROOT/packages/modules/webview/apple"
  )
  HEADER_DEPS+=(
    "$REPO_ROOT"/packages/modules/blur/cxx/include/nve/blur/*.h
    "$REPO_ROOT"/packages/modules/blur/apple/*.h
    "$REPO_ROOT"/packages/modules/video/cxx/include/nve/video/*.h
    "$REPO_ROOT"/packages/modules/video/apple/*.h
    "$REPO_ROOT"/packages/modules/webview/cxx/include/nve/webview/*.h
    "$REPO_ROOT"/packages/modules/webview/apple/*.h
  )
  SRC_FILES+=(
    "$REPO_ROOT/packages/modules/blur/apple/NveAppleBlurSurfaceView.mm"
    "$REPO_ROOT/packages/modules/video/apple/NveAppleVideoPlayerView.mm"
    "$REPO_ROOT/packages/modules/webview/apple/NveAppleWebView.mm"
  )
  EXTRA_FRAMEWORKS+=(
    -framework WebKit
    -framework AVFoundation
    -framework CoreMedia
  )
fi

if [[ "$ENABLE_CAMERA" -eq 1 ]]; then
  COMMON_FLAGS+=(
    -DNVE_ENABLE_CAMERA=1
    -I"$REPO_ROOT/packages/modules/camera/cxx/include"
    -I"$REPO_ROOT/packages/modules/camera/apple"
  )
  HEADER_DEPS+=(
    "$REPO_ROOT"/packages/modules/camera/cxx/include/nve/camera/*.h
    "$REPO_ROOT"/packages/modules/camera/apple/*.h
  )
  SRC_FILES+=(
    "$REPO_ROOT/packages/modules/camera/apple/NveAppleCamera.mm"
  )
fi

CONFIG_STAMP="$BUILD_DIR/.build-config"
CURRENT_CONFIG="${OPT_FLAG}|${IOS_MIN_VERSION}|runtime-canvas-typo|os=${ENABLE_OS_MODULES}|nv=${ENABLE_NATIVE_VIEWS}|cam=${ENABLE_CAMERA}"
if [[ ! -f "$CONFIG_STAMP" ]] || [[ "$(cat "$CONFIG_STAMP")" != "$CURRENT_CONFIG" ]]; then
  rm -rf "$OBJ_DIR"
  mkdir -p "$OBJ_DIR"
  printf '%s' "$CURRENT_CONFIG" > "$CONFIG_STAMP"
fi

needs_rebuild() {
  local obj="$1"
  local src="$2"
  if [[ ! -f "$obj" ]] || [[ "$src" -nt "$obj" ]]; then
    return 0
  fi
  for hdr in "${HEADER_DEPS[@]}"; do
    if [[ -f "$hdr" && "$hdr" -nt "$obj" ]]; then
      return 0
    fi
  done
  return 1
}

OBJ_FILES=()
for src in "${SRC_FILES[@]}"; do
  obj="$OBJ_DIR/$(printf '%s' "$src" | tr '/: ' '___').o"
  OBJ_FILES+=("$obj")
  if needs_rebuild "$obj" "$src"; then
    "${CLANGXX[@]}" "${COMMON_FLAGS[@]}" -fobjc-arc -c "$src" -o "$obj"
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
  ${EXTRA_FRAMEWORKS[@]+"${EXTRA_FRAMEWORKS[@]}"} \
  -liconv \
  -o "$APP_BIN"

echo "==> [3/4] Assembling and ad-hoc signing $APP_BUNDLE..."
cp -f "$SCRIPT_DIR/Info.plist" "$APP_BUNDLE/Info.plist"
cp -f "$RUST_DYLIB" "$APP_BUNDLE/libnve_app.dylib"
chmod u+w "$APP_BUNDLE/libnve_app.dylib"
install_name_tool -id "@executable_path/libnve_app.dylib" "$APP_BUNDLE/libnve_app.dylib"
codesign --force --sign - "$APP_BUNDLE/libnve_app.dylib"
codesign --force --sign - "$APP_BUNDLE"

if [[ "$BUILD_ONLY" -eq 1 ]]; then
  echo "Built standalone iOS Simulator bundle: $APP_BUNDLE"
  exit 0
fi

echo "==> [4/4] Resolving iOS Simulator device, installing, and launching $BUNDLE_ID..."
read -r SIM_UDID SIM_NAME SIM_STATE < <(
  python3 - "$DEVICE_QUERY" <<'PY'
import json, subprocess, sys

query = sys.argv[1].strip()
raw = subprocess.check_output(
    ["xcrun", "simctl", "list", "devices", "available", "-j"], text=True
)
data = json.loads(raw)

candidates = []
for runtime, devices in data.get("devices", {}).items():
    if "iOS" not in runtime:
        continue
    for d in devices:
        if not d.get("isAvailable", False):
            continue
        candidates.append((runtime, d))

if not candidates:
    sys.stderr.write("error: no available iOS Simulator devices found\n")
    sys.exit(1)

candidates.sort(key=lambda item: item[0])

selected = None
if query:
    for _, d in candidates:
        if d.get("udid") == query or d.get("name") == query:
            selected = d
            break
    if selected is None:
        q_low = query.lower()
        for _, d in candidates:
            if q_low in d.get("name", "").lower():
                selected = d
                break
    if selected is None:
        sys.stderr.write(f"error: no available iOS Simulator matching '{query}'\n")
        sys.exit(1)
else:
    iphones = [(rt, d) for rt, d in candidates if "iPhone" in d.get("name", "")]
    pool = iphones if iphones else candidates
    for _, d in pool:
        if d.get("state") == "Booted":
            selected = d
            break
    if selected is None:
        selected = pool[-1][1]

print(selected["udid"], selected["name"].replace(" ", "_"), selected["state"])
PY
)

echo "    Simulator: ${SIM_NAME//_/ } ($SIM_UDID, state=$SIM_STATE)"
if [[ "$SIM_STATE" != "Booted" ]]; then
  xcrun simctl boot "$SIM_UDID"
fi
xcrun simctl bootstatus "$SIM_UDID" -b

if [[ "$HEADLESS" -eq 0 ]]; then
  DEV_DIR="$(xcode-select -p 2>/dev/null || true)"
  if [[ -n "$DEV_DIR" && -d "$DEV_DIR/Applications/Simulator.app" ]]; then
    open "$DEV_DIR/Applications/Simulator.app" --args -CurrentDeviceUDID "$SIM_UDID" || true
  elif [[ -n "$DEV_DIR" && -d "$DEV_DIR/../Applications/DeviceHub.app" ]]; then
    open "$DEV_DIR/../Applications/DeviceHub.app" || true
  else
    open -a Simulator --args -CurrentDeviceUDID "$SIM_UDID" 2>/dev/null || \
      echo "note: Simulator GUI app not found; continuing install/launch on booted device $SIM_UDID"
  fi
fi

xcrun simctl terminate "$SIM_UDID" "$BUNDLE_ID" >/dev/null 2>&1 || true
xcrun simctl install "$SIM_UDID" "$APP_BUNDLE"
xcrun simctl launch "$SIM_UDID" "$BUNDLE_ID"

if [[ -n "$SCREENSHOT_PATH" ]]; then
  sleep 2
  mkdir -p "$(dirname "$SCREENSHOT_PATH")"
  xcrun simctl io "$SIM_UDID" screenshot "$SCREENSHOT_PATH"
  echo "Saved Simulator screenshot to $SCREENSHOT_PATH"
fi
