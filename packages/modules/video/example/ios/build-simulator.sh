#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
EXAMPLE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$EXAMPLE_DIR/../../../.." && pwd)"

BUILD_DIR="${NV_VIDEO_IOS_BUILD_DIR:-$SCRIPT_DIR/build}"
DERIVED_DATA="$BUILD_DIR/DerivedData"
APP_BUNDLE="$BUILD_DIR/NvVideoShowcase.app"
IOS_MIN="16.0"

echo "==> [1/4] Generating NV ABI / Swift bindings..."
(cd "$REPO_ROOT" && RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --locked -q -p nativeview-xtask -- codegen abi >/dev/null)

echo "==> [2/4] Building ShowcaseKit & NativeViewVideoApple for iOS Simulator..."
mkdir -p "$BUILD_DIR" "$APP_BUNDLE"
(
  cd "$EXAMPLE_DIR/macos"
  xcodebuild build \
    -scheme ShowcaseKit \
    -destination 'generic/platform=iOS Simulator' \
    -derivedDataPath "$DERIVED_DATA" \
    CODE_SIGNING_ALLOWED=NO \
    OTHER_SWIFT_FLAGS="-warnings-as-errors" \
    >/dev/null
)

PRODUCTS_DIR="$DERIVED_DATA/Build/Products/Debug-iphonesimulator"
GEN_MODULE_MAPS="$DERIVED_DATA/Build/Intermediates.noindex/GeneratedModuleMaps-iphonesimulator"
SDK_PATH="$(xcrun --sdk iphonesimulator --show-sdk-path)"
TARGET_TRIPLE="arm64-apple-ios${IOS_MIN}-simulator"

SWIFT_OBJ_LIBS=()
while IFS= read -r -d '' lib; do
  SWIFT_OBJ_LIBS+=("$lib")
done < <(find "$PRODUCTS_DIR" -maxdepth 2 \( -name "*.o" -o -name "lib*.a" \) ! -name "*Tests*" -print0)

MODULE_MAP_FLAGS=()
while IFS= read -r -d '' mmap; do
  MODULE_MAP_FLAGS+=(-Xcc "-fmodule-map-file=$mmap")
done < <(find "$GEN_MODULE_MAPS" -maxdepth 1 -name "*.modulemap" -print0 2>/dev/null)

if [[ "${#SWIFT_OBJ_LIBS[@]}" -eq 0 ]]; then
  echo "error: no compiled Swift/ObjC products found under $PRODUCTS_DIR" >&2
  exit 1
fi

echo "==> [3/4] Compiling & linking NvVideoShowcase.app ($TARGET_TRIPLE)..."
xcrun --sdk iphonesimulator swiftc \
  -sdk "$SDK_PATH" \
  -target "$TARGET_TRIPLE" \
  -swift-version 6 \
  -warnings-as-errors \
  -I "$PRODUCTS_DIR" \
  -I "$PRODUCTS_DIR/include" \
  -I "$GEN_MODULE_MAPS" \
  -I "$REPO_ROOT/packages/core/host-swift/Sources/CNvAbi/include" \
  -I "$REPO_ROOT/packages/modules/video/apple/Sources/VideoHybridAbi/include" \
  -I "$REPO_ROOT/packages/modules/video/apple/Sources/NativeViewVideoAppleCore/include" \
  "${MODULE_MAP_FLAGS[@]}" \
  -L "$PRODUCTS_DIR" \
  -L "$PRODUCTS_DIR/PackageFrameworks" \
  -module-name NvVideoShowcase \
  -parse-as-library \
  "$SCRIPT_DIR/Sources/App.swift" \
  "${SWIFT_OBJ_LIBS[@]}" \
  -framework SwiftUI \
  -framework UIKit \
  -framework Foundation \
  -framework AVFoundation \
  -framework CoreMedia \
  -framework QuartzCore \
  -o "$APP_BUNDLE/NvVideoShowcase"

echo "==> [4/4] Writing Info.plist & ad-hoc signing..."
cat > "$APP_BUNDLE/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>NV Video</string>
  <key>CFBundleExecutable</key>
  <string>NvVideoShowcase</string>
  <key>CFBundleIdentifier</key>
  <string>io.github.nativeview.video-showcase</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>NvVideoShowcase</string>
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
  <key>UIDeviceFamily</key>
  <array><integer>1</integer><integer>2</integer></array>
  <key>UILaunchScreen</key>
  <dict/>
</dict>
</plist>
PLIST

codesign --force --sign - "$APP_BUNDLE"
echo "Built iOS Simulator bundle: $APP_BUNDLE"
