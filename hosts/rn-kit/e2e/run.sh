#!/usr/bin/env bash
# Headless iOS Simulator E2E runner for `hosts/rn-kit` (`@nativeview/rn`).
# Builds (or reuses via `--skip-build`) the shared RN kit runtime (`NvRuntime.xcframework` +
# staged Apple/ObjC++ host sources) and thin `examples/embed-card` `rn-pkg`
# (`NvEmbedCardCore.xcframework` + `EmbedCardComponentView.generated.mm`), compiles them into
# an iOS Simulator `.app` bundle, boots an available iPhone Simulator (never shutting down a
# user-booted simulator), verifies dynamic framework loading, `EmbedCardComponentView`
# rendering, binary `nv::host::BinWriter`/`BinReader` props & outbound events, `sizeThatFits`,
# UIKit `hitTest` + tap dispatch, `reset_count`, and clean teardown, then cleans up on EXIT.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
KIT_DIR="$REPO_ROOT/hosts/rn-kit"
CARGO_TARGET_ROOT="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
PKG_DIR="$CARGO_TARGET_ROOT/embed-card-rn-pkg"
SKIP_BUILD=0

while [ $# -gt 0 ]; do
  case "$1" in
    --skip-build) SKIP_BUILD=1; shift ;;
    --pkg-dir) PKG_DIR="$2"; shift 2 ;;
    -h|--help)
      echo "usage: $0 [--skip-build] [--pkg-dir <path>]"
      exit 0
      ;;
    *)
      echo "error: unknown option '$1'" >&2
      exit 2
      ;;
  esac
done

BUNDLE_ID="io.github.nativeview.rn-kit-e2e"
TIMEOUT_SEC="${NV_RN_E2E_TIMEOUT_SEC:-60}"
BOOT_TIMEOUT_SEC="${NV_RN_E2E_BOOT_TIMEOUT_SEC:-120}"

if [ "$SKIP_BUILD" -eq 0 ]; then
  RUSTC_WRAPPER= CARGO_INCREMENTAL=0 \
    cargo run --locked -p nativeview-cli -- build --kit rn --platforms ios-sim
  RUSTC_WRAPPER= CARGO_INCREMENTAL=0 \
    cargo run --locked -p nativeview-cli -- build "$REPO_ROOT/examples/embed-card" \
      --target rn-pkg --platforms ios-sim --out "$PKG_DIR"
fi

RUNTIME_FW="$(find "$KIT_DIR/ios/NvRuntime.xcframework" -maxdepth 2 -name 'NvRuntime.framework' -path '*simulator*' | head -n 1)"
CARD_FW="$(find "$PKG_DIR/ios/NvEmbedCardCore.xcframework" -maxdepth 2 -name 'NvEmbedCardCore.framework' -path '*simulator*' | head -n 1)"
CARD_MM="$PKG_DIR/ios/EmbedCardComponentView.generated.mm"
HOST_DIR="$KIT_DIR/ios/nv-host"

for req in "$RUNTIME_FW" "$CARD_FW" "$CARD_MM" "$HOST_DIR/ios-shell/RCTNvComponentView.mm"; do
  if [ -z "$req" ] || [ ! -e "$req" ]; then
    echo "error: missing required build artifact '$req' (run without --skip-build)" >&2
    exit 1
  fi
done

SIM_INFO="$(xcrun simctl list devices available -j | jq -r '
  [
    .devices | to_entries[]
    | select(.key | contains("iOS"))
    | .key as $rt
    | .value[]
    | select(.isAvailable == true and ((.name // "") | contains("iPhone")))
    | { rt: $rt, name: .name, udid: .udid, state: (.state // "") }
  ]
  | ([ .[] | select(.state == "Booted") ] | last)
    // (sort_by(.rt, .name) | last)
  | if . == null then empty else "\(.udid)\t\(.state)\t\(.name)\t\(.rt)" end
')" || SIM_INFO=""

if [ -z "$SIM_INFO" ]; then
  echo "error: no available iPhone iOS Simulator device found" >&2
  exit 1
fi

IFS=$'\t' read -r SIM_UDID SIM_INITIAL_STATE SIM_NAME SIM_RUNTIME <<<"$SIM_INFO"
WE_BOOTED_SIM=0
TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/nv-rn-kit-e2e.XXXXXX")"
OBJ_DIR="$TMP_DIR/obj"
APP_BUNDLE="$TMP_DIR/NvRnKitE2E.app"
RESULT_FILE="$TMP_DIR/result.json"
APP_LOG="$TMP_DIR/app.log"
ACTIVE_CHILD_PID=""

run_with_timeout() {
  local timeout_sec="$1"
  shift
  "$@" &
  ACTIVE_CHILD_PID=$!
  local elapsed=0
  while kill -0 "$ACTIVE_CHILD_PID" 2>/dev/null; do
    if [ "$elapsed" -ge "$timeout_sec" ]; then
      kill "$ACTIVE_CHILD_PID" 2>/dev/null || true
      sleep 1
      kill -9 "$ACTIVE_CHILD_PID" 2>/dev/null || true
      wait "$ACTIVE_CHILD_PID" 2>/dev/null || true
      ACTIVE_CHILD_PID=""
      return 124
    fi
    sleep 1
    elapsed=$((elapsed + 1))
  done
  local rc=0
  wait "$ACTIVE_CHILD_PID" || rc=$?
  ACTIVE_CHILD_PID=""
  return "$rc"
}

cleanup() {
  if [ -n "${ACTIVE_CHILD_PID:-}" ]; then
    kill -9 "$ACTIVE_CHILD_PID" 2>/dev/null || true
    wait "$ACTIVE_CHILD_PID" 2>/dev/null || true
    ACTIVE_CHILD_PID=""
  fi
  if [ -n "${SIM_UDID:-}" ]; then
    xcrun simctl terminate "$SIM_UDID" "$BUNDLE_ID" >/dev/null 2>&1 || true
    xcrun simctl uninstall "$SIM_UDID" "$BUNDLE_ID" >/dev/null 2>&1 || true
    if [ "$WE_BOOTED_SIM" -eq 1 ]; then
      xcrun simctl shutdown "$SIM_UDID" >/dev/null 2>&1 || true
    fi
  fi
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT

echo "RN Kit iOS Simulator E2E: device='$SIM_NAME' udid=$SIM_UDID runtime=$SIM_RUNTIME (initial=$SIM_INITIAL_STATE)"

# 1. Compile staged RN kit ObjC/ObjC++ host sources + generated EmbedCardComponentView + probe.
SDK_PATH="$(xcrun --sdk iphonesimulator --show-sdk-path)"
ARCH="$(uname -m)"
if [ "$ARCH" = "arm64" ]; then
  TARGET_TRIPLE="arm64-apple-ios16.0-simulator"
else
  TARGET_TRIPLE="x86_64-apple-ios16.0-simulator"
fi

INCLUDES=(
  "-I$HOST_DIR/ios-shell"
  "-I$HOST_DIR/include"
  "-I$HOST_DIR/apple/include"
  "-I$HOST_DIR/apple/Sources/NativeViewAppleCore/include"
  "-I$PKG_DIR/ios"
)

mkdir -p "$OBJ_DIR" "$APP_BUNDLE/Frameworks"
OBJS=()
idx=0

echo "==> Compiling RN kit ObjC/ObjC++ host + EmbedCardComponentView for $TARGET_TRIPLE..."
for src in \
  "$HOST_DIR"/apple/Sources/NativeViewAppleCore/*.m \
  "$HOST_DIR"/apple/*.mm \
  "$HOST_DIR/ios-shell/RCTNvComponentView.mm" \
  "$CARD_MM" \
  "$KIT_DIR/e2e/probe.mm"
do
  [ -f "$src" ] || continue
  obj="$OBJ_DIR/${idx}_$(basename "$src").o"
  idx=$((idx + 1))
  if [[ "$src" == *.m ]]; then
    xcrun --sdk iphonesimulator clang \
      -target "$TARGET_TRIPLE" -isysroot "$SDK_PATH" \
      -std=c11 -fobjc-arc -Wall -Wextra -Werror \
      "${INCLUDES[@]}" -c "$src" -o "$obj"
  else
    xcrun --sdk iphonesimulator clang++ \
      -target "$TARGET_TRIPLE" -isysroot "$SDK_PATH" \
      -std=c++20 -fobjc-arc -Wall -Wextra -Werror -Wno-nullability-extension \
      "${INCLUDES[@]}" -c "$src" -o "$obj"
  fi
  OBJS+=("$obj")
done

RUNTIME_FW_DIR="$(dirname "$RUNTIME_FW")"
xcrun --sdk iphonesimulator clang++ \
  -target "$TARGET_TRIPLE" -isysroot "$SDK_PATH" \
  -fobjc-arc -ObjC \
  -F"$RUNTIME_FW_DIR" \
  -Wl,-rpath,@executable_path/Frameworks \
  "${OBJS[@]}" \
  -framework NvRuntime \
  -framework UIKit -framework Foundation -framework QuartzCore \
  -framework CoreGraphics -framework CoreText -framework ImageIO \
  -framework Security -framework CoreFoundation \
  -liconv -lc++ \
  -o "$APP_BUNDLE/NvRnKitE2E"
chmod +x "$APP_BUNDLE/NvRnKitE2E"

# 2. Embed dynamic NvRuntime.framework + NvEmbedCardCore.framework and sign ad-hoc.
cp -R "$RUNTIME_FW" "$APP_BUNDLE/Frameworks/NvRuntime.framework"
cp -R "$CARD_FW" "$APP_BUNDLE/Frameworks/NvEmbedCardCore.framework"

cat >"$APP_BUNDLE/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>NvRnKitE2E</string>
  <key>CFBundleExecutable</key>
  <string>NvRnKitE2E</string>
  <key>CFBundleIdentifier</key>
  <string>$BUNDLE_ID</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>NvRnKitE2E</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>0.1.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>LSRequiresIPhoneOS</key>
  <true/>
  <key>MinimumOSVersion</key>
  <string>16.0</string>
  <key>UILaunchScreen</key>
  <dict/>
  <key>UIDeviceFamily</key>
  <array>
    <integer>1</integer>
    <integer>2</integer>
  </array>
  <key>UIApplicationSceneManifest</key>
  <dict>
    <key>UIApplicationSupportsMultipleScenes</key>
    <false/>
    <key>UISceneConfigurations</key>
    <dict>
      <key>UIWindowSceneSessionRoleApplication</key>
      <array>
        <dict>
          <key>UISceneConfigurationName</key>
          <string>Default Configuration</string>
          <key>UISceneDelegateClassName</key>
          <string>NvRnKitE2ESceneDelegate</string>
        </dict>
      </array>
    </dict>
  </dict>
</dict>
</plist>
EOF

codesign --force --sign - "$APP_BUNDLE/Frameworks/NvRuntime.framework" >/dev/null 2>&1
codesign --force --sign - "$APP_BUNDLE/Frameworks/NvEmbedCardCore.framework" >/dev/null 2>&1
codesign --force --sign - "$APP_BUNDLE" >/dev/null 2>&1

# 3. Boot simulator headlessly (if not already booted) and wait for SpringBoard readiness.
if [ "$SIM_INITIAL_STATE" != "Booted" ]; then
  xcrun simctl boot "$SIM_UDID" >/dev/null 2>&1 || true
  WE_BOOTED_SIM=1
fi
set +e
run_with_timeout "$BOOT_TIMEOUT_SEC" xcrun simctl bootstatus "$SIM_UDID" -b >/dev/null
BOOT_RC=$?
set -e
if [ "$BOOT_RC" -ne 0 ]; then
  echo "error: iOS Simulator bootstatus failed (exit=$BOOT_RC, udid=$SIM_UDID)" >&2
  exit 1
fi

# 4. Install and launch synchronously with `--console` under a hard timeout.
xcrun simctl install "$SIM_UDID" "$APP_BUNDLE"

set +e
SIMCTL_CHILD_NV_RN_E2E_RESULT_PATH="$RESULT_FILE" \
  xcrun simctl launch --console --terminate-running-process "$SIM_UDID" "$BUNDLE_ID" >"$APP_LOG" 2>&1 &
ACTIVE_CHILD_PID=$!
ELAPSED=0
TIMED_OUT=0
while kill -0 "$ACTIVE_CHILD_PID" 2>/dev/null; do
  if [ "$ELAPSED" -ge "$TIMEOUT_SEC" ]; then
    TIMED_OUT=1
    kill -9 "$ACTIVE_CHILD_PID" 2>/dev/null || true
    xcrun simctl terminate "$SIM_UDID" "$BUNDLE_ID" >/dev/null 2>&1 || true
    break
  fi
  sleep 1
  ELAPSED=$((ELAPSED + 1))
done
wait "$ACTIVE_CHILD_PID"
LAUNCH_RC=$?
ACTIVE_CHILD_PID=""
set -e

if [ "$TIMED_OUT" -ne 0 ] || [ "$LAUNCH_RC" -ne 0 ]; then
  echo "error: RN Kit iOS Simulator E2E failed (timed_out=$TIMED_OUT exit=$LAUNCH_RC)" >&2
  [ -f "$RESULT_FILE" ] && cat "$RESULT_FILE" >&2
  [ -s "$APP_LOG" ] && cat "$APP_LOG" >&2
  exit 1
fi

if [ ! -f "$RESULT_FILE" ]; then
  echo "error: RN Kit iOS Simulator E2E exited 0 without result marker" >&2
  [ -s "$APP_LOG" ] && cat "$APP_LOG" >&2
  exit 1
fi

echo "RN Kit iOS Simulator E2E result: $(cat "$RESULT_FILE")"

jq -e '
  .status == "PASS"
  and .default_interface_resolved == true
  and .node_count >= 5
  and .post_props_title == "RN Sim E2E"
  and .post_props_count == "Count: 3"
  and .post_props_badge == "RN"
  and .hit_test_passed == true
  and .post_tap_count == "Count: 4"
  and .post_reset_count == "Count: 0"
  and .tap_event_source == "button"
  and .reset_event_source == "reset"
  and .increment_event_count >= 2
  and ((.measured_size[0] - 340.0) | fabs <= 1.0)
  and ((.measured_size[1] - 172.0) | fabs <= 1.0)
' "$RESULT_FILE" >/dev/null || {
  echo "error: RN Kit iOS Simulator E2E assertion failed: $(cat "$RESULT_FILE")" >&2
  exit 1
}
