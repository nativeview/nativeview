#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DEMO_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$DEMO_DIR/../../../.." && pwd)"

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

echo "==> [1/6] Generating NVE ABI / Swift headers..."
(cd "$REPO_ROOT" && cargo run --locked -q -p nve-cli -- codegen abi >/dev/null)

echo "==> [2/6] Cross-compiling nve-example-widgets-demo ($RUST_TARGET, $PROFILE)..."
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

echo "==> [3/6] Building NveWidgetsProviderApple & primitive Swift packages for iOS Simulator..."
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

echo "==> [4/6] Compiling & linking NveWidgetsDemo.app + NveWidgetsDemoExtension.appex..."
TOOLCHAIN_DIR="$(cd "$(dirname "$(xcrun --find appintentsmetadataprocessor)")/../.." && pwd)"
META_TMP="$BUILD_DIR/appintents-tmp"
rm -rf "$META_TMP" "$APP_BUNDLE/Metadata.appintents" "$APPEX_BUNDLE/Metadata.appintents"
mkdir -p "$META_TMP/app" "$META_TMP/appex"

# Resolve the flat JSON array of AppIntents protocols for `swiftc -const-gather-protocols-list`.
PROTO_LIST="$META_TMP/const_extract_protocols.json"
XCODE_PROTO_LIST="$DERIVED_DATA/Build/Intermediates.noindex/NveWidgetsApple.build/Debug-iphonesimulator/NveWidgetsProviderApple-t.build/Objects-normal/arm64/NveWidgetsProviderApple_const_extract_protocols.json"
if [[ -f "$XCODE_PROTO_LIST" ]]; then
  cp "$XCODE_PROTO_LIST" "$PROTO_LIST"
else
  cat > "$PROTO_LIST" <<'JSON'
["AppEntity","AppEnum","AppIntent","AppIntentsPackage","AppShortcutProviding","AppShortcutsProvider","DynamicOptionsProvider","EntityQuery","IntentValueQuery","TransientEntity"]
JSON
fi

# Emit supplementary Swift const-values alongside object compilation so `appintentsmetadataprocessor`
# discovers `AppIntentsPackage.includedPackages` and merges `NveWidgetsProviderApple` intents.
cat > "$META_TMP/app/output-file-map.json" <<JSON
{
  "$SCRIPT_DIR/Sources/DemoBridgeBootstrap.swift": {
    "object": "$META_TMP/app/DemoBridgeBootstrap.o",
    "const-values": "$META_TMP/app/DemoBridgeBootstrap.swiftconstvalues"
  },
  "$SCRIPT_DIR/Sources/NveWidgetsDemoApp.swift": {
    "object": "$META_TMP/app/NveWidgetsDemoApp.o",
    "const-values": "$META_TMP/app/NveWidgetsDemoApp.swiftconstvalues"
  }
}
JSON

cat > "$META_TMP/appex/output-file-map.json" <<JSON
{
  "$SCRIPT_DIR/Sources/DemoBridgeBootstrap.swift": {
    "object": "$META_TMP/appex/DemoBridgeBootstrap.o",
    "const-values": "$META_TMP/appex/DemoBridgeBootstrap.swiftconstvalues"
  },
  "$SCRIPT_DIR/Sources/NveWidgetsDemoExtension.swift": {
    "object": "$META_TMP/appex/NveWidgetsDemoExtension.o",
    "const-values": "$META_TMP/appex/NveWidgetsDemoExtension.swiftconstvalues"
  }
}
JSON

xcrun --sdk iphonesimulator swiftc \
  "${COMMON_SWIFTC_FLAGS[@]}" \
  -module-name NveWidgetsDemo \
  -parse-as-library \
  -c \
  -emit-const-values \
  -const-gather-protocols-list "$PROTO_LIST" \
  -output-file-map "$META_TMP/app/output-file-map.json" \
  "$SCRIPT_DIR/Sources/DemoBridgeBootstrap.swift" \
  "$SCRIPT_DIR/Sources/NveWidgetsDemoApp.swift"

xcrun --sdk iphonesimulator swiftc \
  "${COMMON_SWIFTC_FLAGS[@]}" \
  "$META_TMP/app/DemoBridgeBootstrap.o" \
  "$META_TMP/app/NveWidgetsDemoApp.o" \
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
  -module-name NveWidgetsDemoExtension \
  -parse-as-library \
  -application-extension \
  -c \
  -emit-const-values \
  -const-gather-protocols-list "$PROTO_LIST" \
  -output-file-map "$META_TMP/appex/output-file-map.json" \
  "$SCRIPT_DIR/Sources/DemoBridgeBootstrap.swift" \
  "$SCRIPT_DIR/Sources/NveWidgetsDemoExtension.swift"

xcrun --sdk iphonesimulator swiftc \
  "${COMMON_SWIFTC_FLAGS[@]}" \
  -application-extension \
  "$META_TMP/appex/DemoBridgeBootstrap.o" \
  "$META_TMP/appex/NveWidgetsDemoExtension.o" \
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

echo "==> [5/6] Extracting AppIntents Metadata.appintents for .app and .appex..."
PROVIDER_METADATA="$PRODUCTS_DIR/NveWidgetsProviderApple.appintents/Metadata.appintents/extract.actionsdata"
if [[ ! -f "$PROVIDER_METADATA" ]]; then
  echo "error: missing NveWidgetsProviderApple AppIntents metadata at $PROVIDER_METADATA" >&2
  exit 1
fi
XCODE_BUILD_VER="$(xcodebuild -version | awk '/Build version/ {print $3}')"
printf '%s\n' "$PROVIDER_METADATA" > "$META_TMP/static-metadata-files.txt"

extract_appintents_metadata() {
  local module_name="$1"
  local bundle_dir="$2"
  local tmp_dir="$3"
  shift 3
  : > "$tmp_dir/sources.txt"
  : > "$tmp_dir/constvals.txt"
  for src in "$@"; do
    printf '%s\n' "$src" >> "$tmp_dir/sources.txt"
    local base
    base="$(basename "$src" .swift)"
    printf '%s\n' "$tmp_dir/${base}.swiftconstvalues" >> "$tmp_dir/constvals.txt"
  done
  xcrun appintentsmetadataprocessor \
    --toolchain-dir "$TOOLCHAIN_DIR" \
    --module-name "$module_name" \
    --sdk-root "$SDK_PATH" \
    --xcode-version "$XCODE_BUILD_VER" \
    --platform-family iOS \
    --deployment-target "$IOS_MIN" \
    --target-triple "$TARGET_TRIPLE" \
    --source-file-list "$tmp_dir/sources.txt" \
    --swift-const-vals-list "$tmp_dir/constvals.txt" \
    --static-metadata-file-list "$META_TMP/static-metadata-files.txt" \
    --output "$bundle_dir" \
    --force
}

extract_appintents_metadata \
  "NveWidgetsDemo" \
  "$APP_BUNDLE" \
  "$META_TMP/app" \
  "$SCRIPT_DIR/Sources/DemoBridgeBootstrap.swift" \
  "$SCRIPT_DIR/Sources/NveWidgetsDemoApp.swift"

extract_appintents_metadata \
  "NveWidgetsDemoExtension" \
  "$APPEX_BUNDLE" \
  "$META_TMP/appex" \
  "$SCRIPT_DIR/Sources/DemoBridgeBootstrap.swift" \
  "$SCRIPT_DIR/Sources/NveWidgetsDemoExtension.swift"

for actionsdata in \
  "$APP_BUNDLE/Metadata.appintents/extract.actionsdata" \
  "$APPEX_BUNDLE/Metadata.appintents/extract.actionsdata"; do
  if [[ ! -f "$actionsdata" ]] || ! grep -q "NveWidgetActionIntent" "$actionsdata"; then
    echo "error: AppIntents metadata missing NveWidgetActionIntent in $actionsdata" >&2
    exit 1
  fi
done
if ! nm -gU "$APPEX_BUNDLE/NveWidgetsDemoExtension" | grep -q "nve_widget_provider_bootstrap"; then
  echo "error: NveWidgetsDemoExtension binary missing exported nve_widget_provider_bootstrap symbol" >&2
  exit 1
fi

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

echo "==> [6/6] Ad-hoc signing .appex and .app (with Simulator App Group entitlement)..."
ENTITLEMENTS_PLIST="$META_TMP/NveWidgetsDemo.entitlements"
cat > "$ENTITLEMENTS_PLIST" <<'ENTITLEMENTS'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>com.apple.security.application-groups</key>
  <array>
    <string>group.dev.nve.widgets-demo</string>
  </array>
</dict>
</plist>
ENTITLEMENTS
codesign --force --sign - --entitlements "$ENTITLEMENTS_PLIST" "$APPEX_BUNDLE"
codesign --force --sign - --entitlements "$ENTITLEMENTS_PLIST" "$APP_BUNDLE"

echo "Built iOS Simulator bundle: $APP_BUNDLE"
echo "  Embedded WidgetKit .appex: $APPEX_BUNDLE"
echo "  Extracted AppIntents metadata: $APPEX_BUNDLE/Metadata.appintents"
