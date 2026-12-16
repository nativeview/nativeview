#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DEMO_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$DEMO_DIR/../.." && pwd)"

BUILD_DIR="${NV_CHRONO_IOS_BUILD_DIR:-$SCRIPT_DIR/build}"
DERIVED_DATA="$BUILD_DIR/DerivedData"
APP_BUNDLE="$BUILD_DIR/NvChronoWidgetsDemo.app"
APPEX_BUNDLE="$APP_BUNDLE/PlugIns/NvChronoWidgetsDemoExtension.appex"
RUST_TARGET="aarch64-apple-ios-sim"
IOS_MIN="17.0"
PROFILE="debug"
CARGO_FLAGS=()

for arg in "$@"; do
  case "$arg" in
    --release)
      PROFILE="release"
      CARGO_FLAGS=(--release)
      ;;
    --debug)
      PROFILE="debug"
      CARGO_FLAGS=()
      ;;
    *)
      echo "error: unknown flag: $arg" >&2
      exit 2
      ;;
  esac
done

echo "==> [1/6] Cross-compiling nv_chrono_widgets_demo ($RUST_TARGET, $PROFILE)..."
CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$DEMO_DIR/target}"
export CARGO_TARGET_DIR
RUSTC_WRAPPER= cargo build \
  --manifest-path "$DEMO_DIR/Cargo.toml" \
  --lib \
  --target "$RUST_TARGET" \
  "${CARGO_FLAGS[@]}"

RUST_STATICLIB="$CARGO_TARGET_DIR/$RUST_TARGET/$PROFILE/libnv_chrono_widgets_demo.a"
if [[ ! -f "$RUST_STATICLIB" ]]; then
  echo "error: missing Rust staticlib at $RUST_STATICLIB" >&2
  exit 1
fi

echo "==> [2/6] Building NativeViewWidgetsChronoExperimentalApple for iOS Simulator..."
mkdir -p "$BUILD_DIR" "$APP_BUNDLE" "$APPEX_BUNDLE"
(
  cd "$REPO_ROOT/packages/modules/widgets/chrono-archive"
  xcodebuild build \
    -scheme NativeViewWidgetsChronoExperimentalApple \
    -destination 'generic/platform=iOS Simulator' \
    -derivedDataPath "$DERIVED_DATA" \
    CODE_SIGNING_ALLOWED=NO \
    ENABLE_CODE_COVERAGE=NO \
    OTHER_SWIFT_FLAGS="-warnings-as-errors" \
    >/dev/null
)

PRODUCTS_DIR="$DERIVED_DATA/Build/Products/Debug-iphonesimulator"
SDK_PATH="$(xcrun --sdk iphonesimulator --show-sdk-path)"
TARGET_TRIPLE="arm64-apple-ios${IOS_MIN}-simulator"

SWIFT_OBJ_LIBS=()
for obj in \
  "$PRODUCTS_DIR/CNvChronoInterceptor.o" \
  "$PRODUCTS_DIR/NativeViewWidgetsChronoExperimentalApple.o"; do
  if [[ -f "$obj" ]]; then
    SWIFT_OBJ_LIBS+=("$obj")
  fi
done
if [[ "${#SWIFT_OBJ_LIBS[@]}" -eq 0 ]]; then
  while IFS= read -r -d '' lib; do
    SWIFT_OBJ_LIBS+=("$lib")
  done < <(find "$PRODUCTS_DIR" -maxdepth 2 \( -name "*.o" -o -name "lib*.a" \) ! -name "*Tests*" -print0)
fi

COMMON_SWIFTC_FLAGS=(
  -sdk "$SDK_PATH"
  -target "$TARGET_TRIPLE"
  -swift-version 6
  -warnings-as-errors
  -DNV_WIDGETS_CHRONO_EXPERIMENTAL
  -I "$PRODUCTS_DIR"
  -I "$PRODUCTS_DIR/include"
  -I "$REPO_ROOT/packages/modules/widgets/chrono-archive/include"
  -L "$PRODUCTS_DIR"
  -L "$PRODUCTS_DIR/PackageFrameworks"
)

echo "==> [3/6] Compiling & linking NvChronoWidgetsDemo.app + NvChronoWidgetsDemoExtension.appex..."
TOOLCHAIN_DIR="$(cd "$(dirname "$(xcrun --find appintentsmetadataprocessor)")/../.." && pwd)"
META_TMP="$BUILD_DIR/appintents-tmp"
rm -rf "$META_TMP" "$APP_BUNDLE/Metadata.appintents" "$APPEX_BUNDLE/Metadata.appintents"
mkdir -p "$META_TMP/appex"

PROTO_LIST="$META_TMP/const_extract_protocols.json"
cat > "$PROTO_LIST" <<'JSON'
["AppEntity","AppEnum","AppIntent","AppIntentsPackage","AppShortcutProviding","AppShortcutsProvider","DynamicOptionsProvider","EntityQuery","IntentValueQuery","TransientEntity"]
JSON

cat > "$META_TMP/appex/output-file-map.json" <<JSON
{
  "$SCRIPT_DIR/Sources/DemoBootstrap.swift": {
    "object": "$META_TMP/appex/DemoBootstrap.o",
    "const-values": "$META_TMP/appex/DemoBootstrap.swiftconstvalues"
  },
  "$SCRIPT_DIR/Sources/DemoExtension.swift": {
    "object": "$META_TMP/appex/DemoExtension.o",
    "const-values": "$META_TMP/appex/DemoExtension.swiftconstvalues"
  }
}
JSON

xcrun --sdk iphonesimulator swiftc \
  "${COMMON_SWIFTC_FLAGS[@]}" \
  -module-name NvChronoWidgetsDemo \
  -parse-as-library \
  "$SCRIPT_DIR/Sources/DemoBootstrap.swift" \
  "$SCRIPT_DIR/Sources/DemoApp.swift" \
  "${SWIFT_OBJ_LIBS[@]}" \
  "$RUST_STATICLIB" \
  -framework SwiftUI \
  -framework UIKit \
  -framework WidgetKit \
  -framework AppIntents \
  -framework Foundation \
  -o "$APP_BUNDLE/NvChronoWidgetsDemo"

xcrun --sdk iphonesimulator swiftc \
  "${COMMON_SWIFTC_FLAGS[@]}" \
  -module-name NvChronoWidgetsDemoExtension \
  -parse-as-library \
  -application-extension \
  -c \
  -emit-const-values \
  -const-gather-protocols-list "$PROTO_LIST" \
  -output-file-map "$META_TMP/appex/output-file-map.json" \
  "$SCRIPT_DIR/Sources/DemoBootstrap.swift" \
  "$SCRIPT_DIR/Sources/DemoExtension.swift"

xcrun --sdk iphonesimulator swiftc \
  "${COMMON_SWIFTC_FLAGS[@]}" \
  -application-extension \
  "$META_TMP/appex/DemoBootstrap.o" \
  "$META_TMP/appex/DemoExtension.o" \
  "${SWIFT_OBJ_LIBS[@]}" \
  "$RUST_STATICLIB" \
  -Xlinker -e -Xlinker _NSExtensionMain \
  -framework SwiftUI \
  -framework WidgetKit \
  -framework AppIntents \
  -framework Foundation \
  -o "$APPEX_BUNDLE/NvChronoWidgetsDemoExtension"

echo "==> [4/6] Extracting AppIntents Metadata.appintents for .appex..."
PROVIDER_METADATA="$PRODUCTS_DIR/NativeViewWidgetsChronoExperimentalApple.appintents/Metadata.appintents/extract.actionsdata"
XCODE_BUILD_VER="$(xcodebuild -version | awk '/Build version/ {print $3}')"
: > "$META_TMP/static-metadata-files.txt"
if [[ -f "$PROVIDER_METADATA" ]]; then
  printf '%s\n' "$PROVIDER_METADATA" >> "$META_TMP/static-metadata-files.txt"
fi
cat > "$META_TMP/appex/sources.txt" <<TXT
$SCRIPT_DIR/Sources/DemoBootstrap.swift
$SCRIPT_DIR/Sources/DemoExtension.swift
TXT
cat > "$META_TMP/appex/constvals.txt" <<TXT
$META_TMP/appex/DemoBootstrap.swiftconstvalues
$META_TMP/appex/DemoExtension.swiftconstvalues
TXT

xcrun appintentsmetadataprocessor \
  --toolchain-dir "$TOOLCHAIN_DIR" \
  --module-name NvChronoWidgetsDemoExtension \
  --binary-file "$APPEX_BUNDLE/NvChronoWidgetsDemoExtension" \
  --bundle-identifier "io.github.nativeview.chrono-widgets-demo.widgets" \
  --compile-time-extraction \
  --sdk-root "$SDK_PATH" \
  --xcode-version "$XCODE_BUILD_VER" \
  --platform-family iOS \
  --deployment-target "$IOS_MIN" \
  --target-triple "$TARGET_TRIPLE" \
  --source-file-list "$META_TMP/appex/sources.txt" \
  --swift-const-vals-list "$META_TMP/appex/constvals.txt" \
  --static-metadata-file-list "$META_TMP/static-metadata-files.txt" \
  --output "$APPEX_BUNDLE" \
  --force

echo "==> [5/6] Writing Info.plists (with NSAllowsLocalNetworking for localhost streaming)..."
cat > "$APP_BUNDLE/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>NV Chrono</string>
  <key>CFBundleExecutable</key>
  <string>NvChronoWidgetsDemo</string>
  <key>CFBundleIdentifier</key>
  <string>io.github.nativeview.chrono-widgets-demo</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>NvChronoWidgetsDemo</string>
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
  <key>NSAppTransportSecurity</key>
  <dict>
    <key>NSAllowsLocalNetworking</key>
    <true/>
  </dict>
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
  <string>NV Chrono</string>
  <key>CFBundleExecutable</key>
  <string>NvChronoWidgetsDemoExtension</string>
  <key>CFBundleIdentifier</key>
  <string>io.github.nativeview.chrono-widgets-demo.widgets</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>NvChronoWidgetsDemoExtension</string>
  <key>CFBundlePackageType</key>
  <string>XPC!</string>
  <key>CFBundleShortVersionString</key>
  <string>0.1.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>MinimumOSVersion</key>
  <string>17.0</string>
  <key>NSAppTransportSecurity</key>
  <dict>
    <key>NSAllowsLocalNetworking</key>
    <true/>
  </dict>
  <key>NSExtension</key>
  <dict>
    <key>NSExtensionPointIdentifier</key>
    <string>com.apple.widgetkit-extension</string>
  </dict>
</dict>
</plist>
PLIST

echo "==> [6/6] Ad-hoc signing .appex and .app..."
ENTITLEMENTS_PLIST="$META_TMP/NvChronoWidgetsDemo.entitlements"
cat > "$ENTITLEMENTS_PLIST" <<'ENTITLEMENTS'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>com.apple.security.application-groups</key>
  <array>
    <string>group.io.github.nativeview.chrono-widgets-demo</string>
  </array>
</dict>
</plist>
ENTITLEMENTS
codesign --force --sign - --entitlements "$ENTITLEMENTS_PLIST" "$APPEX_BUNDLE"
codesign --force --sign - --entitlements "$ENTITLEMENTS_PLIST" "$APP_BUNDLE"

echo "Built iOS Simulator bundle: $APP_BUNDLE"
echo "  Embedded WidgetKit .appex: $APPEX_BUNDLE"
echo "  Extracted AppIntents metadata: $APPEX_BUNDLE/Metadata.appintents"
