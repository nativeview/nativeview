#!/usr/bin/env bash
# Compiles all Darwin Flutter plugins (`webview`, `video`, `clipboard`, and `notifications` under
# `flutter/darwin`) with `-warnings-as-errors` / `-Werror` against the official macOS and iOS Simulator SDKs
# + Flutter xcframeworks, and executes the live macOS `WKWebView`, `AVPlayer`, `NSPasteboard`, and
# `Notifications` runtime test binaries.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

if [ "$(uname -s)" != "Darwin" ]; then
  echo "[flutter-darwin] skipping on non-Darwin host ($(uname -s))"
  exit 0
fi

FLUTTER_BIN="$(command -v flutter || true)"
if [ -z "$FLUTTER_BIN" ]; then
  echo "[flutter-darwin] error: flutter not found on PATH" >&2
  exit 1
fi
FLUTTER_ROOT="$(cd "$(dirname "$FLUTTER_BIN")/.." && pwd)"

MACOS_FW_DIR="$FLUTTER_ROOT/bin/cache/artifacts/engine/darwin-x64/FlutterMacOS.xcframework/macos-arm64_x86_64"
IOS_SIM_FW_DIR="$FLUTTER_ROOT/bin/cache/artifacts/engine/ios/Flutter.xcframework/ios-arm64_x86_64-simulator"

if [ ! -d "$MACOS_FW_DIR/FlutterMacOS.framework" ] || [ ! -d "$IOS_SIM_FW_DIR/Flutter.framework" ]; then
  echo "[flutter-darwin] Flutter Darwin engine xcframeworks missing; running flutter precache --macos --ios..."
  "$FLUTTER_BIN" precache --macos --ios --no-android --no-web --no-linux --no-windows --no-fuchsia
fi

MACOS_SDK="$(xcrun --sdk macosx --show-sdk-path)"
IOS_SIM_SDK="$(xcrun --sdk iphonesimulator --show-sdk-path)"
HOST_ARCH="$(uname -m)"
MACOS_TARGET="${HOST_ARCH}-apple-macos13.0"
IOS_SIM_TARGET="${HOST_ARCH}-apple-ios16.0-simulator"

WEBVIEW_CLASSES="$REPO_ROOT/packages/modules/webview/flutter/darwin/Classes"
WEBVIEW_TESTS="$REPO_ROOT/packages/modules/webview/flutter/darwin/Tests"
VIDEO_CLASSES="$REPO_ROOT/packages/modules/video/flutter/darwin/Classes"
VIDEO_TESTS="$REPO_ROOT/packages/modules/video/flutter/darwin/Tests"
CLIPBOARD_CLASSES="$REPO_ROOT/packages/modules/clipboard/flutter/darwin/Classes"
CLIPBOARD_TESTS="$REPO_ROOT/packages/modules/clipboard/flutter/darwin/Tests"
NOTIFICATIONS_CLASSES="$REPO_ROOT/packages/modules/notifications/flutter/darwin/Classes"
NOTIFICATIONS_TESTS="$REPO_ROOT/packages/modules/notifications/flutter/darwin/Tests"
NOTIFICATIONS_CORE_INC="$REPO_ROOT/packages/modules/notifications/apple/Sources/NativeViewNotificationsAppleCore/include"
NOTIFICATIONS_POLICY_INC="$REPO_ROOT/packages/modules/notifications/cxx/include"
NOTIFICATIONS_ABI_INC="$REPO_ROOT/packages/core/host-cxx/include"

if command -v node >/dev/null 2>&1 && [ -f "$REPO_ROOT/scripts/lib/verify-spec-stamp.mjs" ]; then
  node "$REPO_ROOT/scripts/lib/verify-spec-stamp.mjs" \
    packages/modules/webview \
    packages/modules/video \
    packages/modules/clipboard \
    packages/modules/notifications
fi

for generated in \
  "$WEBVIEW_CLASSES/NvWebviewPolicy.generated.swift" \
  "$VIDEO_CLASSES/NvVideoPolicy.generated.swift" \
  "$CLIPBOARD_CLASSES/NvClipboardPolicy.generated.swift" \
  "$NOTIFICATIONS_POLICY_INC/nv/notifications/nv_notifications_policy.generated.h" \
  "$NOTIFICATIONS_POLICY_INC/nv/notifications/NotificationsHybridAbi.generated.h" \
  "$NOTIFICATIONS_POLICY_INC/nv/notifications/NotificationsHybridWire.generated.h" \
  "$NOTIFICATIONS_ABI_INC/nv/generated/nv_wire_c11.generated.h" \
  "$NOTIFICATIONS_ABI_INC/nv/generated/nv_abi.generated.h"; do
  if [ ! -f "$generated" ]; then
    echo "[flutter-darwin] error: missing generated policy file $generated (run \`cargo xtask codegen abi\`)" >&2
    exit 1
  fi
done

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/nv-flutter-darwin-tests.XXXXXX")"
trap 'rm -rf "$WORK_DIR"' EXIT

echo "[flutter-darwin] typechecking webview plugin (macOS $MACOS_TARGET)..."
xcrun swiftc -typecheck -warnings-as-errors \
  -sdk "$MACOS_SDK" \
  -target "$MACOS_TARGET" \
  -F "$MACOS_FW_DIR" \
  "$WEBVIEW_CLASSES"/*.swift

echo "[flutter-darwin] typechecking webview plugin (iOS Simulator $IOS_SIM_TARGET)..."
xcrun swiftc -typecheck -warnings-as-errors \
  -sdk "$IOS_SIM_SDK" \
  -target "$IOS_SIM_TARGET" \
  -F "$IOS_SIM_FW_DIR" \
  "$WEBVIEW_CLASSES"/*.swift

echo "[flutter-darwin] typechecking video plugin (macOS $MACOS_TARGET)..."
xcrun swiftc -typecheck -warnings-as-errors \
  -sdk "$MACOS_SDK" \
  -target "$MACOS_TARGET" \
  -F "$MACOS_FW_DIR" \
  "$VIDEO_CLASSES"/*.swift

echo "[flutter-darwin] typechecking video plugin (iOS Simulator $IOS_SIM_TARGET)..."
xcrun swiftc -typecheck -warnings-as-errors \
  -sdk "$IOS_SIM_SDK" \
  -target "$IOS_SIM_TARGET" \
  -F "$IOS_SIM_FW_DIR" \
  "$VIDEO_CLASSES"/*.swift

echo "[flutter-darwin] typechecking clipboard plugin (macOS $MACOS_TARGET)..."
xcrun swiftc -typecheck -warnings-as-errors \
  -sdk "$MACOS_SDK" \
  -target "$MACOS_TARGET" \
  -F "$MACOS_FW_DIR" \
  "$CLIPBOARD_CLASSES"/*.swift

echo "[flutter-darwin] typechecking clipboard plugin (iOS Simulator $IOS_SIM_TARGET)..."
xcrun swiftc -typecheck -warnings-as-errors \
  -sdk "$IOS_SIM_SDK" \
  -target "$IOS_SIM_TARGET" \
  -F "$IOS_SIM_FW_DIR" \
  "$CLIPBOARD_CLASSES"/*.swift

echo "[flutter-darwin] building & running live macOS WKWebView runtime tests..."
xcrun swiftc -warnings-as-errors -parse-as-library \
  -sdk "$MACOS_SDK" \
  -target "$MACOS_TARGET" \
  -F "$MACOS_FW_DIR" \
  -Xlinker -rpath -Xlinker "$MACOS_FW_DIR" \
  -framework FlutterMacOS -framework WebKit -framework AppKit -framework Foundation \
  "$WEBVIEW_CLASSES"/*.swift \
  "$WEBVIEW_TESTS/Runtime.swift" \
  -o "$WORK_DIR/webview_darwin_tests"
"$WORK_DIR/webview_darwin_tests"

echo "[flutter-darwin] building & running live macOS AVPlayer runtime tests..."
xcrun swiftc -warnings-as-errors -parse-as-library \
  -sdk "$MACOS_SDK" \
  -target "$MACOS_TARGET" \
  -F "$MACOS_FW_DIR" \
  -Xlinker -rpath -Xlinker "$MACOS_FW_DIR" \
  -framework FlutterMacOS -framework AVFoundation -framework CoreMedia -framework QuartzCore -framework AppKit -framework Foundation \
  "$VIDEO_CLASSES"/*.swift \
  "$VIDEO_TESTS/Runtime.swift" \
  -o "$WORK_DIR/video_darwin_tests"
"$WORK_DIR/video_darwin_tests"

echo "[flutter-darwin] building & running live macOS NSPasteboard runtime tests..."
xcrun swiftc -warnings-as-errors -parse-as-library \
  -sdk "$MACOS_SDK" \
  -target "$MACOS_TARGET" \
  -F "$MACOS_FW_DIR" \
  -Xlinker -rpath -Xlinker "$MACOS_FW_DIR" \
  -framework FlutterMacOS -framework AppKit -framework Foundation \
  "$CLIPBOARD_CLASSES"/*.swift \
  "$CLIPBOARD_TESTS/Runtime.swift" \
  -o "$WORK_DIR/clipboard_darwin_tests"
"$WORK_DIR/clipboard_darwin_tests"

echo "[flutter-darwin] compiling notifications plugin (iOS Simulator $IOS_SIM_TARGET)..."
for source in "$NOTIFICATIONS_CLASSES"/*.m; do
  xcrun clang -c -fobjc-arc -Wall -Wextra -Werror \
    -isysroot "$IOS_SIM_SDK" -target "$IOS_SIM_TARGET" \
    -F "$IOS_SIM_FW_DIR" \
    -I "$NOTIFICATIONS_CLASSES" -I "$NOTIFICATIONS_CORE_INC" -I "$NOTIFICATIONS_POLICY_INC" -I "$NOTIFICATIONS_ABI_INC" \
    "$source" -o "$WORK_DIR/notifications_ios_$(basename "$source" .m).o"
done

echo "[flutter-darwin] building & running live macOS Notifications runtime tests..."
xcrun clang -fobjc-arc -Wall -Wextra -Werror \
  -isysroot "$MACOS_SDK" -target "$MACOS_TARGET" \
  -F "$MACOS_FW_DIR" -Wl,-rpath,"$MACOS_FW_DIR" \
  -I "$NOTIFICATIONS_CLASSES" -I "$NOTIFICATIONS_CORE_INC" -I "$NOTIFICATIONS_POLICY_INC" -I "$NOTIFICATIONS_ABI_INC" \
  -framework FlutterMacOS -framework AppKit -framework Foundation -framework UserNotifications \
  "$NOTIFICATIONS_CLASSES"/*.m \
  "$NOTIFICATIONS_TESTS"/*.m \
  -o "$WORK_DIR/notifications_darwin_tests"
"$WORK_DIR/notifications_darwin_tests"
