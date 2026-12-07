#!/usr/bin/env bash
# Headless iOS Simulator E2E runner for `hosts/rn-kit` (`@nativeview/rn`).
# Builds (or reuses via `--skip-build`) the shared RN kit runtime (`NvRuntime.xcframework` +
# staged Apple/ObjC++ host sources) and thin `examples/embed-card` `rn-pkg`
# (`NvEmbedCardCore.xcframework` + `EmbedCardComponentView.generated.mm`), compiles them into
# an iOS Simulator `.app` bundle, boots an available iPhone Simulator (never shutting down a
# user-booted simulator), verifies dynamic framework loading, `EmbedCardComponentView`
# auto-attach & rendering, binary `nv::host::BinWriter`/`BinReader` props & outbound events,
# `sizeThatFits`, `NvAppleNodePressRecognizer`, UIKit `hitTest` + tap dispatch, `reset_count`,
# and ARC teardown, then cleans up on EXIT/INT/TERM.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
# shellcheck source=scripts/lib/ios-sim-e2e.sh
source "$REPO_ROOT/scripts/lib/ios-sim-e2e.sh"

KIT_DIR="$REPO_ROOT/hosts/rn-kit"
CARGO_TARGET_ROOT="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
PKG_DIR="$CARGO_TARGET_ROOT/embed-card-rn-pkg"
SKIP_BUILD=0

while [ $# -gt 0 ]; do
  case "$1" in
    --skip-build) SKIP_BUILD=1; shift ;;
    --pkg-dir)
      if [ $# -lt 2 ]; then
        echo "error: --pkg-dir requires a path argument" >&2
        exit 2
      fi
      PKG_DIR="$2"
      shift 2
      ;;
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
  RUSTC_WRAPPER='' CARGO_INCREMENTAL=0 \
    cargo run --locked -p nativeview-cli -- build --kit rn --platforms ios-sim
  RUSTC_WRAPPER='' CARGO_INCREMENTAL=0 \
    cargo run --locked -p nativeview-cli -- build "$REPO_ROOT/examples/embed-card" \
      --target rn-pkg --platforms ios-sim --out "$PKG_DIR"
fi

RUNTIME_FW="$(nv_ios_sim_find_framework "$KIT_DIR/ios/NvRuntime.xcframework" 'NvRuntime.framework')"
CARD_FW="$(nv_ios_sim_find_framework "$PKG_DIR/ios/NvEmbedCardCore.xcframework" 'NvEmbedCardCore.framework')"
CARD_MM="$PKG_DIR/ios/EmbedCardComponentView.generated.mm"
HOST_DIR="$KIT_DIR/ios/nv-host"

for req in "$RUNTIME_FW" "$CARD_FW" "$CARD_MM" "$HOST_DIR/ios-shell/RCTNvComponentView.mm"; do
  if [ -z "$req" ] || [ ! -e "$req" ]; then
    echo "error: missing required build artifact '$req' (run without --skip-build)" >&2
    exit 1
  fi
done

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/nv-rn-kit-e2e.XXXXXX")"
OBJ_DIR="$TMP_DIR/obj"
APP_BUNDLE="$TMP_DIR/NvRnKitE2E.app"
RESULT_FILE="$TMP_DIR/result.json"
APP_LOG="$TMP_DIR/app.log"
nv_ios_sim_register_traps
nv_ios_sim_discover

nv_ios_sim_log_device "RN Kit iOS Simulator E2E"

# 1. Compile staged RN kit ObjC/ObjC++ host sources + generated EmbedCardComponentView + probe.
SDK_PATH="$(xcrun --sdk iphonesimulator --show-sdk-path)"
ARCH="$(uname -m)"
if [ "$ARCH" = "arm64" ]; then
  TARGET_TRIPLE="arm64-apple-ios16.0-simulator"
else
  TARGET_TRIPLE="x86_64-apple-ios16.0-simulator"
fi

INCLUDES=(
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
  extra_inc=()
  if [ "$src" = "$HOST_DIR/ios-shell/RCTNvComponentView.mm" ] || [ "$src" = "$CARD_MM" ]; then
    extra_inc+=("-I$HOST_DIR/ios-shell")
  fi
  if [[ "$src" == *.m ]]; then
    xcrun --sdk iphonesimulator clang \
      -target "$TARGET_TRIPLE" -isysroot "$SDK_PATH" \
      -std=c11 -fobjc-arc -Wall -Wextra -Werror \
      "${INCLUDES[@]}" "${extra_inc[@]}" -c "$src" -o "$obj"
  else
    xcrun --sdk iphonesimulator clang++ \
      -target "$TARGET_TRIPLE" -isysroot "$SDK_PATH" \
      -std=c++20 -fobjc-arc -Wall -Wextra -Werror -Wno-nullability-extension \
      "${INCLUDES[@]}" "${extra_inc[@]}" -c "$src" -o "$obj"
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

# 3. Boot simulator, install, and launch synchronously under hard timeouts.
nv_ios_sim_boot "$BOOT_TIMEOUT_SEC"
nv_ios_sim_install_and_launch "$APP_BUNDLE" "$TIMEOUT_SEC" "$RESULT_FILE" "$APP_LOG" \
  SIMCTL_CHILD_NV_RN_E2E_RESULT_PATH="$RESULT_FILE"

echo "RN Kit iOS Simulator E2E result: $(cat "$RESULT_FILE")"

jq -e '
  .status == "PASS"
  and .default_interface_resolved == true
  and .node_count >= 5
  and .post_props_title == "RN Sim E2E"
  and .post_props_count == "Count: 3"
  and .post_props_badge == "RN"
  and .press_recognizer_attached == true
  and .hit_test_passed == true
  and .post_tap_count == "Count: 4"
  and .post_reset_count == "Count: 0"
  and .tap_event_source == "button"
  and .reset_event_source == "reset"
  and .increment_event_count >= 2
  and .teardown_deallocated == true
  and ((.measured_size[0] - 340.0) | fabs <= 1.0)
  and ((.measured_size[1] - 172.0) | fabs <= 1.0)
' "$RESULT_FILE" >/dev/null || {
  echo "error: RN Kit iOS Simulator E2E assertion failed: $(cat "$RESULT_FILE")" >&2
  exit 1
}
