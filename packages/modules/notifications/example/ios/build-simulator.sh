#!/usr/bin/env bash
# Builds NvNotificationsShowcase.app for the iOS Simulator with an embedded Notification Service
# Extension (PlugIns/NvNotificationsServiceExtension.appex). The extension links only
# NativeViewNotificationsExtensionApple (Foundation + UserNotifications): no Rust runtime, no CNvAbi,
# no UIKit/SwiftUI.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
EXAMPLE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
MODULE_DIR="$(cd "$EXAMPLE_DIR/.." && pwd)"
REPO_ROOT="$(cd "$MODULE_DIR/../../.." && pwd)"

BUILD_DIR="${NV_NOTIFICATIONS_IOS_BUILD_DIR:-$SCRIPT_DIR/build}"
APP_NAME="NvNotificationsShowcase"
BUNDLE_ID="io.github.nativeview.notifications-showcase"
APPEX_NAME="NvNotificationsServiceExtension"
APP_GROUP="group.${BUNDLE_ID}"
IOS_MIN="16.0"

mkdir -p "$BUILD_DIR"
BUILD_DIR="$(cd "$BUILD_DIR" && pwd)"
# Ad-hoc signing cannot carry the restricted `aps-environment` entitlement (launch fails); the
# Simulator delivers `simctl push` payloads without it.
ENTITLEMENTS="$BUILD_DIR/showcase.entitlements"
cat > "$ENTITLEMENTS" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>com.apple.security.application-groups</key>
  <array><string>${APP_GROUP}</string></array>
</dict>
</plist>
PLIST

"$REPO_ROOT/scripts/build-ios-showcase.sh" \
  --package-dir "$EXAMPLE_DIR/macos" \
  --scheme ShowcaseKit \
  --source "$SCRIPT_DIR/Sources/App.swift" \
  --app-name "$APP_NAME" \
  --display-name "NV Notifications" \
  --bundle-id "$BUNDLE_ID" \
  --build-dir "$BUILD_DIR" \
  --ios-min "$IOS_MIN" \
  --entitlements "$ENTITLEMENTS" \
  --extra-plist "  <key>UIBackgroundModes</key>
  <array><string>remote-notification</string></array>" \
  --include "$MODULE_DIR/apple/Sources/NotificationsHybridAbi/include" \
  --include "$MODULE_DIR/apple/Sources/NativeViewNotificationsAppleCore/include" \
  --include "$MODULE_DIR/cxx/include" \
  --framework UserNotifications

SIM_ARCH="${NV_IOS_SIM_ARCH:-$(uname -m)}"
TARGET_TRIPLE="${SIM_ARCH}-apple-ios${IOS_MIN}-simulator"
APP_BUNDLE="$BUILD_DIR/${APP_NAME}.app"
APPEX_BUNDLE="$APP_BUNDLE/PlugIns/${APPEX_NAME}.appex"
EXT_DERIVED="$BUILD_DIR/ExtensionDerivedData"
EXT_PRODUCTS="$EXT_DERIVED/Build/Products/Debug-iphonesimulator"
SDK_PATH="$(xcrun --sdk iphonesimulator --show-sdk-path)"

echo "==> Building NativeViewNotificationsExtensionApple for iOS Simulator (${SIM_ARCH})..."
XCODE_LOG="$BUILD_DIR/xcodebuild-extension.log"
if ! (
  cd "$MODULE_DIR"
  xcodebuild build \
    -scheme NativeViewNotificationsExtensionApple \
    -destination 'generic/platform=iOS Simulator' \
    -derivedDataPath "$EXT_DERIVED" \
    ARCHS="$SIM_ARCH" \
    ONLY_ACTIVE_ARCH=YES \
    CODE_SIGNING_ALLOWED=NO \
    APPLICATION_EXTENSION_API_ONLY=YES \
    OTHER_SWIFT_FLAGS='$(inherited) -warnings-as-errors' \
    >"$XCODE_LOG" 2>&1
); then
  cat "$XCODE_LOG" >&2
  exit 1
fi
rm -f "$XCODE_LOG"
EXT_OBJ="$EXT_PRODUCTS/NativeViewNotificationsExtensionApple.o"
if [[ ! -f "$EXT_OBJ" ]]; then
  echo "error: missing $EXT_OBJ" >&2
  exit 1
fi

echo "==> Compiling & linking ${APPEX_NAME}.appex (${TARGET_TRIPLE})..."
rm -rf "$APPEX_BUNDLE"
mkdir -p "$APPEX_BUNDLE"
xcrun --sdk iphonesimulator swiftc \
  -sdk "$SDK_PATH" \
  -target "$TARGET_TRIPLE" \
  -swift-version 6 \
  -warnings-as-errors \
  -application-extension \
  -I "$EXT_PRODUCTS" \
  -module-name "$APPEX_NAME" \
  -parse-as-library \
  "$SCRIPT_DIR/Sources/ServiceExtension/NotificationService.swift" \
  "$EXT_OBJ" \
  -Xlinker -e -Xlinker _NSExtensionMain \
  -framework Foundation \
  -framework UserNotifications \
  -o "$APPEX_BUNDLE/$APPEX_NAME"

cat > "$APPEX_BUNDLE/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>NV Notifications Service</string>
  <key>CFBundleExecutable</key>
  <string>${APPEX_NAME}</string>
  <key>CFBundleIdentifier</key>
  <string>${BUNDLE_ID}.service</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>${APPEX_NAME}</string>
  <key>CFBundlePackageType</key>
  <string>XPC!</string>
  <key>CFBundleShortVersionString</key>
  <string>0.1.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>MinimumOSVersion</key>
  <string>${IOS_MIN}</string>
  <key>NSExtension</key>
  <dict>
    <key>NSExtensionPointIdentifier</key>
    <string>com.apple.usernotifications.service</string>
    <key>NSExtensionPrincipalClass</key>
    <string>${APPEX_NAME}.NotificationService</string>
  </dict>
</dict>
</plist>
PLIST

# The extension must stay free of the runtime and UI frameworks (service extensions run under a
# tight memory limit).
if otool -L "$APPEX_BUNDLE/$APPEX_NAME" | grep -qE 'UIKit|SwiftUI|libnv_runtime'; then
  echo "error: ${APPEX_NAME} links UIKit/SwiftUI/libnv_runtime:" >&2
  otool -L "$APPEX_BUNDLE/$APPEX_NAME" >&2
  exit 1
fi
if nm -g "$APPEX_BUNDLE/$APPEX_NAME" | grep -qE ' _nv_(runtime|abi)_| _nv_notifications_apple_'; then
  echo "error: ${APPEX_NAME} pulled in NativeView runtime/ABI/core symbols" >&2
  exit 1
fi

echo "==> Signing .appex, then re-signing the .app around it..."
codesign --force --sign - --entitlements "$ENTITLEMENTS" "$APPEX_BUNDLE"
codesign --force --sign - --entitlements "$ENTITLEMENTS" "$APP_BUNDLE"
codesign --verify --deep --strict "$APP_BUNDLE"

APPEX_BYTES="$(stat -f %z "$APPEX_BUNDLE/$APPEX_NAME")"
echo "Built iOS Simulator bundle: $APP_BUNDLE"
echo "  Embedded Notification Service Extension: $APPEX_BUNDLE (${APPEX_BYTES} bytes)"
