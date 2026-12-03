#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"

APP_PKG="nve-studio-workspace"
BUILD_ONLY=0
HEADLESS=0
RELEASE=0
PAIR_ONLY=0
REUSE_SHELL=0
PAIR_URI=""
PAIR_DEV=0
PAIR_DEV_PKG=""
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
  --pair-only             Build/launch NveIosShell.app without bundling a local iOS Rust
                          cdylib (skips aarch64-apple-ios-sim app cross-compile; connect via
                          --pair-uri, --pair-dev, or an nve://pair?... deep link).
  --pair-uri <uri>        Connect the launched Simulator shell to a live `nve dev --pair` or
                          `nve pair` URI (implies --pair-only; preserves state across edits).
  --pair-dev [pkg]        Auto-discover the active worktree's `nve dev --pair` URI from
                          `session.json` and connect without bundling an iOS app cdylib
                          (implies --pair-only).
  --reuse-shell           Skip rebuilding libnve_runtime.a and ObjC++ when NveIosShell.app
                          already exists (fast reconnect/launch for hot-reload loops).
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
    --pair-only)
      PAIR_ONLY=1
      shift
      ;;
    --reuse-shell)
      REUSE_SHELL=1
      shift
      ;;
    --pair-uri)
      [[ $# -ge 2 ]] || { echo "error: --pair-uri requires an argument" >&2; exit 2; }
      PAIR_URI="$2"
      PAIR_ONLY=1
      shift 2
      ;;
    --pair-dev)
      PAIR_DEV=1
      PAIR_ONLY=1
      if [[ $# -ge 2 && "$2" != -* ]]; then
        PAIR_DEV_PKG="$2"
        shift 2
      else
        shift
      fi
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
      APP_PKG_EXPLICIT=1
      shift
      ;;
  esac
done

if [[ -z "$PAIR_DEV_PKG" && "${APP_PKG_EXPLICIT:-0}" -eq 1 ]]; then
  PAIR_DEV_PKG="$APP_PKG"
fi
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
CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"

if [[ "$PAIR_DEV" -eq 1 ]]; then
  echo "==> Discovering live worktree \`nve dev --pair\` session..."
  STATUS_ARGS=(dev status --json)
  if [[ -n "$PAIR_DEV_PKG" ]]; then
    STATUS_ARGS+=(--package "$PAIR_DEV_PKG")
  fi
  STATUS_JSON="$(cd "$REPO_ROOT" && cargo run --locked -q -p nve-cli -- "${STATUS_ARGS[@]}")"
  PAIR_URI="$(python3 -c 'import json,sys; d=json.load(sys.stdin); print((d.get("session") or {}).get("pair_uri") or "")' <<<"$STATUS_JSON")"
  if [[ -z "$PAIR_URI" ]]; then
    echo "error: live \`nve dev\` session has no pair_uri; start it with \`--pair\`." >&2
    exit 1
  fi
  echo "    Paired URI: $PAIR_URI"
fi

CONFIG_STAMP="$BUILD_DIR/.build-config"
CURRENT_CONFIG="${OPT_FLAG}|${IOS_MIN_VERSION}|runtime-canvas-typo|os=${ENABLE_OS_MODULES}|nv=${ENABLE_NATIVE_VIEWS}|cam=${ENABLE_CAMERA}"

if [[ "$PAIR_ONLY" -eq 1 ]]; then
  echo "==> [1/4] Skipping Rust app cdylib cross-compile (--pair-only)."
else
  echo "==> [1/4] Building Rust crate '$APP_PKG' for $RUST_TARGET ($PROFILE_DIR)..."
  if ! rustup target list --installed | grep -qx "$RUST_TARGET"; then
    echo "error: Rust target '$RUST_TARGET' is not installed. Run: rustup target add $RUST_TARGET" >&2
    exit 1
  fi

  (
    cd "$REPO_ROOT"
    cargo build -p "$APP_PKG" --lib --target "$RUST_TARGET" ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"}
  )

  RUST_DYLIB="$CARGO_TARGET_DIR/$RUST_TARGET/$PROFILE_DIR/lib${APP_LIB}.dylib"
  if [[ ! -f "$RUST_DYLIB" ]]; then
    echo "error: expected Rust cdylib not found at $RUST_DYLIB" >&2
    exit 1
  fi
fi

if [[ "$REUSE_SHELL" -eq 1 && -x "$APP_BIN" && -f "$CONFIG_STAMP" && "$(cat "$CONFIG_STAMP")" == "$CURRENT_CONFIG" ]]; then
  echo "==> [2/4] Reusing existing iOS Simulator host binary (--reuse-shell): $APP_BIN"
else
  echo "==> [2/4] Building libnve_runtime + compiling the iOS Simulator host binary..."
  if ! rustup target list --installed | grep -qx "$RUST_TARGET"; then
    echo "error: Rust target '$RUST_TARGET' is not installed. Run: rustup target add $RUST_TARGET" >&2
    exit 1
  fi
  (
    cd "$REPO_ROOT"
    cargo run --locked -q -p nve-cli -- codegen abi >/dev/null
    cargo rustc --locked -p nve-runtime --lib --crate-type staticlib --target "$RUST_TARGET" ${CARGO_PROFILE_ARGS[@]+"${CARGO_PROFILE_ARGS[@]}"}
  )
  RUNTIME_LIB="$CARGO_TARGET_DIR/$RUST_TARGET/$PROFILE_DIR/libnve_runtime.a"
  if [[ ! -f "$RUNTIME_LIB" ]]; then
    echo "error: expected libnve_runtime staticlib not found at $RUNTIME_LIB" >&2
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
  -I"$REPO_ROOT/packages/core/host-cxx/include"
  -I"$REPO_ROOT/packages/modules/canvas/cxx/include"
  -I"$REPO_ROOT/packages/modules/svg/cxx/include"
  -I"$REPO_ROOT/hosts/apple-common"
  -I"$REPO_ROOT/hosts/apple-common/Sources/NveAppleCore/include"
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
  "$REPO_ROOT"/hosts/apple-common/Sources/NveAppleCore/include/*.h
  "$REPO_ROOT/hosts/ios-shell/RCTNveComponentView.h"
)

SRC_FILES=(
  "$REPO_ROOT"/hosts/apple-common/Sources/NveAppleCore/*.m
  "$REPO_ROOT"/hosts/apple-common/*.mm
  "$REPO_ROOT/hosts/ios-shell/NveIosOsModules.mm"
  "$REPO_ROOT/hosts/ios-shell/RCTNveComponentView.mm"
  "$REPO_ROOT/hosts/ios-shell/main.mm"
)
EXTRA_FRAMEWORKS=()

if [[ "$ENABLE_OS_MODULES" -eq 1 ]]; then
  COMMON_FLAGS+=(-DNVE_ENABLE_OS_MODULES=1)
  shopt -s nullglob
  for _mod in app-scene clipboard filesystem secure-store linking system-env haptics; do
    COMMON_FLAGS+=(
      -I"$REPO_ROOT/packages/modules/$_mod/cxx/include"
      -I"$REPO_ROOT/packages/modules/$_mod/apple"
    )
    for _core_inc in "$REPO_ROOT/packages/modules/$_mod/apple/Sources/"*Core/include; do
      COMMON_FLAGS+=(-I"$_core_inc")
      HEADER_DEPS+=("$_core_inc/"*.h)
    done
    HEADER_DEPS+=(
      "$REPO_ROOT/packages/modules/$_mod/cxx/include/nve/"*/*.h
      "$REPO_ROOT/packages/modules/$_mod/cxx/include/nve/"*/*.hpp
      "$REPO_ROOT/packages/modules/$_mod/apple/"*.h
      "$REPO_ROOT/packages/modules/$_mod/apple/"*.hpp
    )
    SRC_FILES+=(
      "$REPO_ROOT/packages/modules/$_mod/apple/Sources/"*Core/*.m
      "$REPO_ROOT/packages/modules/$_mod/apple/"*.mm
    )
  done
  shopt -u nullglob
  HEADER_DEPS+=("$REPO_ROOT/hosts/ios-shell/NveIosOsModules.h")
  EXTRA_FRAMEWORKS+=(
    -framework Security
    -framework UniformTypeIdentifiers
    -framework UserNotifications
  )
fi

if [[ "$ENABLE_NATIVE_VIEWS" -eq 1 ]]; then
  COMMON_FLAGS+=(
    -DNVE_ENABLE_NATIVE_VIEWS=1
    -I"$REPO_ROOT/packages/modules/blur/cxx/include"
    -I"$REPO_ROOT/packages/modules/blur/apple"
    -I"$REPO_ROOT/packages/modules/blur/apple/Sources/NveBlurAppleCore/include"
    -I"$REPO_ROOT/packages/modules/video/cxx/include"
    -I"$REPO_ROOT/packages/modules/video/apple"
    -I"$REPO_ROOT/packages/modules/video/apple/Sources/NveVideoAppleCore/include"
    -I"$REPO_ROOT/packages/modules/webview/cxx/include"
    -I"$REPO_ROOT/packages/modules/webview/apple"
    -I"$REPO_ROOT/packages/modules/webview/apple/Sources/NveWebViewAppleCore/include"
  )
  HEADER_DEPS+=(
    "$REPO_ROOT"/packages/modules/blur/cxx/include/nve/blur/*.h
    "$REPO_ROOT"/packages/modules/blur/apple/*.h
    "$REPO_ROOT"/packages/modules/blur/apple/Sources/NveBlurAppleCore/include/*.h
    "$REPO_ROOT"/packages/modules/video/cxx/include/nve/video/*.h
    "$REPO_ROOT"/packages/modules/video/cxx/include/nve/video/*.hpp
    "$REPO_ROOT"/packages/modules/video/apple/*.h
    "$REPO_ROOT"/packages/modules/video/apple/Sources/NveVideoAppleCore/*.h
    "$REPO_ROOT"/packages/modules/video/apple/Sources/NveVideoAppleCore/include/*.h
    "$REPO_ROOT"/packages/modules/webview/cxx/include/nve/webview/*.h
    "$REPO_ROOT"/packages/modules/webview/cxx/include/nve/webview/*.hpp
    "$REPO_ROOT"/packages/modules/webview/apple/*.h
    "$REPO_ROOT"/packages/modules/webview/apple/Sources/NveWebViewAppleCore/*.h
    "$REPO_ROOT"/packages/modules/webview/apple/Sources/NveWebViewAppleCore/include/*.h
  )
  SRC_FILES+=(
    "$REPO_ROOT/packages/modules/blur/apple/Sources/NveBlurAppleCore/nve_blur_apple_core.m"
    "$REPO_ROOT/packages/modules/blur/apple/NveAppleBlurSurfaceView.mm"
    "$REPO_ROOT/packages/modules/video/apple/Sources/NveVideoAppleCore/nve_video_apple_core.m"
    "$REPO_ROOT/packages/modules/video/apple/Sources/NveVideoAppleCore/nve_video_apple_session.m"
    "$REPO_ROOT/packages/modules/video/apple/NveVideoApple.mm"
    "$REPO_ROOT/packages/modules/video/apple/NveAppleVideoPlayerView.mm"
    "$REPO_ROOT/packages/modules/webview/apple/Sources/NveWebViewAppleCore/nve_webview_apple_core.m"
    "$REPO_ROOT/packages/modules/webview/apple/Sources/NveWebViewAppleCore/nve_webview_apple_ops.m"
    "$REPO_ROOT/packages/modules/webview/apple/NveWebViewApple.mm"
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
    -I"$REPO_ROOT/packages/modules/camera/apple/Sources/NveCameraAppleCore/include"
    -I"$REPO_ROOT/packages/modules/camera/apple/Sources/NveCameraAppleCore"
  )
  HEADER_DEPS+=(
    "$REPO_ROOT"/packages/modules/camera/cxx/include/nve/camera/*.h
    "$REPO_ROOT"/packages/modules/camera/cxx/include/nve/camera/*.hpp
    "$REPO_ROOT"/packages/modules/camera/apple/*.h
    "$REPO_ROOT"/packages/modules/camera/apple/Sources/NveCameraAppleCore/include/*.h
    "$REPO_ROOT"/packages/modules/camera/apple/Sources/NveCameraAppleCore/*.h
  )
  SRC_FILES+=(
    "$REPO_ROOT"/packages/modules/camera/apple/Sources/NveCameraAppleCore/*.m
    "$REPO_ROOT/packages/modules/camera/apple/NveAppleCamera.mm"
  )
  EXTRA_FRAMEWORKS+=(
    -framework AVFoundation
    -framework CoreMedia
    -framework CoreVideo
    -framework VideoToolbox
  )
fi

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
  ${EXTRA_FRAMEWORKS[@]+"${EXTRA_FRAMEWORKS[@]}"} \
  -liconv \
  -o "$APP_BIN"
fi

echo "==> [3/4] Assembling and ad-hoc signing $APP_BUNDLE..."
cp -f "$SCRIPT_DIR/Info.plist" "$APP_BUNDLE/Info.plist"
if [[ "$PAIR_ONLY" -eq 1 ]]; then
  rm -f "$APP_BUNDLE/libnve_app.dylib"
else
  cp -f "$RUST_DYLIB" "$APP_BUNDLE/libnve_app.dylib"
  chmod u+w "$APP_BUNDLE/libnve_app.dylib"
  install_name_tool -id "@executable_path/libnve_app.dylib" "$APP_BUNDLE/libnve_app.dylib"
  codesign --force --sign - "$APP_BUNDLE/libnve_app.dylib"
fi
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
if [[ -n "$PAIR_URI" ]]; then
  SIMCTL_CHILD_NVE_PAIR_CONNECT="$PAIR_URI" xcrun simctl launch "$SIM_UDID" "$BUNDLE_ID"
else
  xcrun simctl launch "$SIM_UDID" "$BUNDLE_ID"
fi

if [[ -n "$SCREENSHOT_PATH" ]]; then
  sleep 2
  mkdir -p "$(dirname "$SCREENSHOT_PATH")"
  xcrun simctl io "$SIM_UDID" screenshot "$SCREENSHOT_PATH"
  echo "Saved Simulator screenshot to $SCREENSHOT_PATH"
fi
