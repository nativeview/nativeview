#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DEMO_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$DEMO_DIR/../.." && pwd)"

BUILD_DIR="${NVE_WIDGETS_IOS_BUILD_DIR:-$SCRIPT_DIR/build}"
DERIVED_DATA="$BUILD_DIR/DerivedData"
APP_BUNDLE="$BUILD_DIR/NveWidgetsDemo.app"
APPEX_BUNDLE="$APP_BUNDLE/PlugIns/NveWidgetsDemoExtension.appex"
RUST_TARGET="aarch64-apple-ios-sim"
IOS_MIN="17.0"
PROFILE="release"
CARGO_FLAGS=(--release)

for arg in "$@"; do
  case "$arg" in
    --debug)
      PROFILE="debug"
      CARGO_FLAGS=()
      ;;
    -h|--help)
      echo "Usage: $0 [--debug]"
      echo "Builds NveWidgetsDemo.app + embedded WidgetKit NveWidgetsDemoExtension.appex for iOS Simulator."
      exit 0
      ;;
    *)
      echo "error: unknown flag: $arg" >&2
      exit 2
      ;;
  esac
done

echo "==> [1/5] Generating NVE ABI / Swift headers..."
(cd "$REPO_ROOT" && cargo run --locked -q -p nve-cli -- codegen abi >/dev/null)

echo "==> [2/5] Cross-compiling nve-example-widgets-demo ($RUST_TARGET, $PROFILE)..."
CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
export CARGO_TARGET_DIR
cargo build \
  --manifest-path "$DEMO_DIR/Cargo.toml" \
  --lib \
  --target "$RUST_TARGET" \
  "${CARGO_FLAGS[@]}"

RUST_STATICLIB="$CARGO_TARGET_DIR/$RUST_TARGET/$PROFILE/libnve_widgets_demo.a"
if [[ ! -f "$RUST_STATICLIB" ]]; then
  echo "error: missing Rust staticlib at $RUST_STATICLIB" >&2
  exit 1
fi

echo "==> [3/5] Building NveWidgetsProviderApple & primitive Swift packages for iOS Simulator..."
mkdir -p "$BUILD_DIR" "$APP_BUNDLE" "$APPEX_BUNDLE"
(
  cd "$REPO_ROOT/packages/modules/widgets"
  xcodebuild build \
    -scheme NveWidgetsProviderApple \
    -destination 'generic/platform=iOS Simulator' \
    -derivedDataPath "$DERIVED_DATA" \
    CODE_SIGNING_ALLOWED=NO \
    OTHER_SWIFT_FLAGS="-warnings-as-errors" \
    >/dev/null
)

PRODUCTS_DIR="$DERIVED_DATA/Build/Products/Debug-iphonesimulator"
SDK_PATH="$(xcrun --sdk iphonesimulator --show-sdk-path)"
TARGET_TRIPLE="arm64-apple-ios${IOS_MIN}-simulator"

SWIFT_OBJ_LIBS=()
for obj in \
  "$PRODUCTS_DIR/NveHost.o" \
  "$PRODUCTS_DIR/NveSvgApple.o" \
  "$PRODUCTS_DIR/NveGaugeApple.o" \
  "$PRODUCTS_DIR/NveProgressApple.o" \
  "$PRODUCTS_DIR/NveDateTextApple.o" \
  "$PRODUCTS_DIR/NveToggleApple.o" \
  "$PRODUCTS_DIR/NveWidgetsHostApple.o" \
  "$PRODUCTS_DIR/NveWidgetsProviderApple.o"; do
  if [[ -f "$obj" ]]; then
    SWIFT_OBJ_LIBS+=("$obj")
  fi
done
if [[ "${#SWIFT_OBJ_LIBS[@]}" -eq 0 ]]; then
  # Fallback for archive-packaged SwiftPM products.
  while IFS= read -r -d '' lib; do
    SWIFT_OBJ_LIBS+=("$lib")
  done < <(find "$PRODUCTS_DIR" -maxdepth 2 \( -name "*.o" -o -name "lib*.a" \) ! -name "*Tests*" -print0)
fi

COMMON_SWIFTC_FLAGS=(
  -sdk "$SDK_PATH"
  -target "$TARGET_TRIPLE"
  -swift-version 6
  -warnings-as-errors
  -I "$PRODUCTS_DIR"
  -I "$PRODUCTS_DIR/include"
  -I "$REPO_ROOT/packages/core/host-swift/Sources/CNveAbi/include"
  -I "$REPO_ROOT/packages/modules/widgets/include"
  -I "$REPO_ROOT/packages/modules/widgets/apple/Sources/CNveWidgetsScene/include"
  -L "$PRODUCTS_DIR"
  -L "$PRODUCTS_DIR/PackageFrameworks"
)

echo "==> [4/5] Compiling & linking NveWidgetsDemo.app + NveWidgetsDemoExtension.appex..."
xcrun --sdk iphonesimulator swiftc \
  "${COMMON_SWIFTC_FLAGS[@]}" \
  -parse-as-library \
  "$SCRIPT_DIR/Sources/DemoBridgeBootstrap.swift" \
  "$SCRIPT_DIR/Sources/NveWidgetsDemoApp.swift" \
  "${SWIFT_OBJ_LIBS[@]}" \
  "$RUST_STATICLIB" \
  -framework SwiftUI \
  -framework UIKit \
  -framework WidgetKit \
  -framework AppIntents \
  -framework Foundation \
  -framework CoreGraphics \
  -framework ImageIO \
  -o "$APP_BUNDLE/NveWidgetsDemo"

xcrun --sdk iphonesimulator swiftc \
  "${COMMON_SWIFTC_FLAGS[@]}" \
  -parse-as-library \
  -application-extension \
  "$SCRIPT_DIR/Sources/DemoBridgeBootstrap.swift" \
  "$SCRIPT_DIR/Sources/NveWidgetsDemoExtension.swift" \
  "${SWIFT_OBJ_LIBS[@]}" \
  "$RUST_STATICLIB" \
  -Xlinker -e -Xlinker _NSExtensionMain \
  -framework SwiftUI \
  -framework WidgetKit \
  -framework AppIntents \
  -framework Foundation \
  -framework CoreGraphics \
  -framework ImageIO \
  -o "$APPEX_BUNDLE/NveWidgetsDemoExtension"

cat > "$APP_BUNDLE/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>NVE Widgets</string>
  <key>CFBundleExecutable</key>
  <string>NveWidgetsDemo</string>
  <key>CFBundleIdentifier</key>
  <string>dev.nve.widgets-demo</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>NveWidgetsDemo</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>0.1.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>LSRequiresIPhoneOS</key>
  <true/>
  <key>MinimumOSVersion</key>
  <string>17.0</string>
  <key>UIDeviceFamily</key>
  <array><integer>1</integer><integer>2</integer></array>
  <key>UILaunchScreen</key>
  <dict/>
</dict>
</plist>
PLIST

cat > "$APPEX_BUNDLE/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>NVE Widgets</string>
  <key>CFBundleExecutable</key>
  <string>NveWidgetsDemoExtension</string>
  <key>CFBundleIdentifier</key>
  <string>dev.nve.widgets-demo.widgets</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>NveWidgetsDemoExtension</string>
  <key>CFBundlePackageType</key>
  <string>XPC!</string>
  <key>CFBundleShortVersionString</key>
  <string>0.1.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>MinimumOSVersion</key>
  <string>17.0</string>
  <key>NSExtension</key>
  <dict>
    <key>NSExtensionPointIdentifier</key>
    <string>com.apple.widgetkit-extension</string>
  </dict>
</dict>
</plist>
PLIST

echo "==> [5/5] Ad-hoc signing .appex and .app..."
codesign --force --sign - "$APPEX_BUNDLE"
codesign --force --sign - "$APP_BUNDLE"

echo "Built iOS Simulator bundle: $APP_BUNDLE"
echo "  Embedded WidgetKit .appex: $APPEX_BUNDLE"
