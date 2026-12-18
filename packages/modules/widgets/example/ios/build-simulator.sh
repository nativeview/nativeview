#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DEMO_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$DEMO_DIR/../../../.." && pwd)"

BUILD_DIR="${NV_WIDGETS_IOS_BUILD_DIR:-$SCRIPT_DIR/build}"
DERIVED_DATA="$BUILD_DIR/DerivedData"
APP_BUNDLE="$BUILD_DIR/NvWidgetsDemo.app"
APPEX_BUNDLE="$APP_BUNDLE/PlugIns/NvWidgetsDemoExtension.appex"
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
      echo "Builds NvWidgetsDemo.app + embedded WidgetKit NvWidgetsDemoExtension.appex for iOS Simulator."
      exit 0
      ;;
    *)
      echo "error: unknown flag: $arg" >&2
      exit 2
      ;;
  esac
done

echo "==> [1/6] Generating NV ABI / Swift headers..."
(cd "$REPO_ROOT" && cargo run --locked -q -p nativeview-xtask -- codegen abi >/dev/null)

echo "==> [2/6] Cross-compiling nativeview-example-widgets-demo ($RUST_TARGET, $PROFILE)..."
CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
export CARGO_TARGET_DIR
cargo build \
  --manifest-path "$DEMO_DIR/Cargo.toml" \
  --lib \
  --target "$RUST_TARGET" \
  "${CARGO_FLAGS[@]}"

RUST_STATICLIB="$CARGO_TARGET_DIR/$RUST_TARGET/$PROFILE/libnativeview_widgets_demo.a"
if [[ ! -f "$RUST_STATICLIB" ]]; then
  echo "error: missing Rust staticlib at $RUST_STATICLIB" >&2
  exit 1
fi

echo "==> [3/6] Building NativeViewWidgetsProviderApple, NativeViewWidgetsHostApple & primitive Swift packages for iOS Simulator..."
mkdir -p "$BUILD_DIR" "$APP_BUNDLE" "$APPEX_BUNDLE"
(
  cd "$REPO_ROOT/packages/modules/widgets"
  xcodebuild build \
    -scheme NativeViewWidgetsProviderApple \
    -destination 'generic/platform=iOS Simulator' \
    -derivedDataPath "$DERIVED_DATA" \
    CODE_SIGNING_ALLOWED=NO \
    OTHER_SWIFT_FLAGS="-warnings-as-errors" \
    >/dev/null
  xcodebuild build \
    -scheme NativeViewWidgetsHostApple \
    -destination 'generic/platform=iOS Simulator' \
    -derivedDataPath "$DERIVED_DATA" \
    CODE_SIGNING_ALLOWED=NO \
    OTHER_SWIFT_FLAGS="-warnings-as-errors" \
    >/dev/null
)

PRODUCTS_DIR="$DERIVED_DATA/Build/Products/Debug-iphonesimulator"
SDK_PATH="$(xcrun --sdk iphonesimulator --show-sdk-path)"
TARGET_TRIPLE="arm64-apple-ios${IOS_MIN}-simulator"

SWIFT_PROVIDER_OBJ_LIBS=()
for obj in \
  "$PRODUCTS_DIR/NativeViewHost.o" \
  "$PRODUCTS_DIR/NativeViewAdaptivePaintApple.o" \
  "$PRODUCTS_DIR/NativeViewGlassApple.o" \
  "$PRODUCTS_DIR/NativeViewLinkingTables.o" \
  "$PRODUCTS_DIR/NativeViewMediaFit.o" \
  "$PRODUCTS_DIR/NativeViewImageApple.o" \
  "$PRODUCTS_DIR/NativeViewSvgApple.o" \
  "$PRODUCTS_DIR/NativeViewGaugeApple.o" \
  "$PRODUCTS_DIR/NativeViewProgressApple.o" \
  "$PRODUCTS_DIR/NativeViewDateTextApple.o" \
  "$PRODUCTS_DIR/NativeViewToggleApple.o" \
  "$PRODUCTS_DIR/NativeViewWidgetsSharedApple.o" \
  "$PRODUCTS_DIR/NativeViewWidgetsProviderApple.o"; do
  if [[ -f "$obj" ]]; then
    SWIFT_PROVIDER_OBJ_LIBS+=("$obj")
  fi
done
if [[ "${#SWIFT_PROVIDER_OBJ_LIBS[@]}" -eq 0 ]]; then
  # Fallback for archive-packaged SwiftPM products.
  while IFS= read -r -d '' lib; do
    SWIFT_PROVIDER_OBJ_LIBS+=("$lib")
  done < <(find "$PRODUCTS_DIR" -maxdepth 2 \( -name "*.o" -o -name "lib*.a" \) ! -name "*Tests*" ! -name "*HostApple*" ! -name "*WidgetsHybridAbi*" -print0)
fi

SWIFT_APP_OBJ_LIBS=("${SWIFT_PROVIDER_OBJ_LIBS[@]}")
for obj in \
  "$PRODUCTS_DIR/NativeViewHostAbi.o" \
  "$PRODUCTS_DIR/WidgetsHybridAbi.o" \
  "$PRODUCTS_DIR/NativeViewWidgetsHostApple.o"; do
  if [[ -f "$obj" ]]; then
    SWIFT_APP_OBJ_LIBS+=("$obj")
  fi
done

COMMON_SWIFTC_FLAGS=(
  -sdk "$SDK_PATH"
  -target "$TARGET_TRIPLE"
  -swift-version 6
  -warnings-as-errors
  -I "$PRODUCTS_DIR"
  -I "$PRODUCTS_DIR/include"
  -I "$REPO_ROOT/packages/core/host-swift/Sources/CNvAbi/include"
  -I "$REPO_ROOT/packages/modules/widgets/include"
  -I "$REPO_ROOT/packages/modules/widgets/apple/Sources/CNvWidgetsScene/include"
  -I "$REPO_ROOT/packages/modules/widgets/apple/Sources/WidgetsHybridAbi/include"
  -L "$PRODUCTS_DIR"
  -L "$PRODUCTS_DIR/PackageFrameworks"
)

echo "==> [4/6] Compiling & linking NvWidgetsDemo.app + NvWidgetsDemoExtension.appex..."
TOOLCHAIN_DIR="$(cd "$(dirname "$(xcrun --find appintentsmetadataprocessor)")/../.." && pwd)"
META_TMP="$BUILD_DIR/appintents-tmp"
rm -rf "$META_TMP" "$APP_BUNDLE/Metadata.appintents" "$APPEX_BUNDLE/Metadata.appintents"
mkdir -p "$META_TMP/app" "$META_TMP/appex"

# Resolve the flat JSON array of AppIntents protocols for `swiftc -const-gather-protocols-list`.
PROTO_LIST="$META_TMP/const_extract_protocols.json"
XCODE_PROTO_LIST="$DERIVED_DATA/Build/Intermediates.noindex/NativeViewWidgetsApple.build/Debug-iphonesimulator/NativeViewWidgetsProviderApple-t.build/Objects-normal/arm64/NvWidgetsProviderApple_const_extract_protocols.json"
if [[ -f "$XCODE_PROTO_LIST" ]]; then
  cp "$XCODE_PROTO_LIST" "$PROTO_LIST"
else
  cat > "$PROTO_LIST" <<'JSON'
["AppEntity","AppEnum","AppIntent","AppIntentsPackage","AppShortcutProviding","AppShortcutsProvider","DynamicOptionsProvider","EntityQuery","IntentValueQuery","TransientEntity"]
JSON
fi

# Emit supplementary Swift const-values alongside object compilation so `appintentsmetadataprocessor`
# discovers `AppIntentsPackage.includedPackages` and merges `NativeViewWidgetsProviderApple` intents.
cat > "$META_TMP/appex/output-file-map.json" <<JSON
{
  "$SCRIPT_DIR/Sources/DemoBridgeBootstrap.swift": {
    "object": "$META_TMP/appex/DemoBridgeBootstrap.o",
    "const-values": "$META_TMP/appex/DemoBridgeBootstrap.swiftconstvalues"
  },
  "$SCRIPT_DIR/Sources/DemoExtension.swift": {
    "object": "$META_TMP/appex/NvWidgetsDemoExtension.o",
    "const-values": "$META_TMP/appex/DemoExtension.swiftconstvalues"
  }
}
JSON

xcrun --sdk iphonesimulator swiftc \
  "${COMMON_SWIFTC_FLAGS[@]}" \
  -module-name NvWidgetsDemo \
  -parse-as-library \
  "$SCRIPT_DIR/Sources/DemoBridgeBootstrap.swift" \
  "$SCRIPT_DIR/Sources/DemoApp.swift" \
  "${SWIFT_APP_OBJ_LIBS[@]}" \
  "$RUST_STATICLIB" \
  -framework SwiftUI \
  -framework UIKit \
  -framework WidgetKit \
  -framework ActivityKit \
  -framework AppIntents \
  -framework Foundation \
  -framework CoreGraphics \
  -framework ImageIO \
  -o "$APP_BUNDLE/NvWidgetsDemo"

xcrun --sdk iphonesimulator swiftc \
  "${COMMON_SWIFTC_FLAGS[@]}" \
  -module-name NvWidgetsDemoExtension \
  -parse-as-library \
  -application-extension \
  -c \
  -emit-const-values \
  -const-gather-protocols-list "$PROTO_LIST" \
  -output-file-map "$META_TMP/appex/output-file-map.json" \
  "$SCRIPT_DIR/Sources/DemoBridgeBootstrap.swift" \
  "$SCRIPT_DIR/Sources/DemoExtension.swift"

xcrun --sdk iphonesimulator swiftc \
  "${COMMON_SWIFTC_FLAGS[@]}" \
  -application-extension \
  "$META_TMP/appex/DemoBridgeBootstrap.o" \
  "$META_TMP/appex/NvWidgetsDemoExtension.o" \
  "${SWIFT_PROVIDER_OBJ_LIBS[@]}" \
  "$RUST_STATICLIB" \
  -Xlinker -e -Xlinker _NSExtensionMain \
  -framework SwiftUI \
  -framework WidgetKit \
  -framework ActivityKit \
  -framework AppIntents \
  -framework Foundation \
  -framework CoreGraphics \
  -framework ImageIO \
  -o "$APPEX_BUNDLE/NvWidgetsDemoExtension"

echo "==> [5/6] Extracting AppIntents Metadata.appintents strictly for .appex..."
PROVIDER_METADATA="$PRODUCTS_DIR/NativeViewWidgetsProviderApple.appintents/Metadata.appintents/extract.actionsdata"
if [[ ! -f "$PROVIDER_METADATA" ]]; then
  echo "error: missing NativeViewWidgetsProviderApple AppIntents metadata at $PROVIDER_METADATA" >&2
  exit 1
fi
XCODE_BUILD_VER="$(xcodebuild -version | awk '/Build version/ {print $3}')"
printf '%s\n' "$PROVIDER_METADATA" > "$META_TMP/static-metadata-files.txt"

extract_appintents_metadata() {
  local module_name="$1"
  local bundle_id="$2"
  local bundle_dir="$3"
  local tmp_dir="$4"
  shift 4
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
    --binary-file "$bundle_dir/$module_name" \
    --bundle-identifier "$bundle_id" \
    --compile-time-extraction \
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

# Keep `NvWidgetActionIntent` strictly in `.appex` so iOS runs interactive widget taps
# in-process inside the extension instead of waking the main `.app` process.
extract_appintents_metadata \
  "NvWidgetsDemoExtension" \
  "io.github.nativeview.widgets-demo.widgets" \
  "$APPEX_BUNDLE" \
  "$META_TMP/appex" \
  "$SCRIPT_DIR/Sources/DemoBridgeBootstrap.swift" \
  "$SCRIPT_DIR/Sources/DemoExtension.swift"

APPEX_ACTIONSDATA="$APPEX_BUNDLE/Metadata.appintents/extract.actionsdata"
if [[ ! -f "$APPEX_ACTIONSDATA" ]] || ! grep -q "NvWidgetActionIntent" "$APPEX_ACTIONSDATA"; then
  echo "error: AppIntents metadata missing NvWidgetActionIntent in $APPEX_ACTIONSDATA" >&2
  exit 1
fi
if ! grep -q "NvLiveActivityActionIntent" "$APPEX_ACTIONSDATA"; then
  echo "error: AppIntents metadata missing NvLiveActivityActionIntent in $APPEX_ACTIONSDATA" >&2
  exit 1
fi
if plutil -extract actions.NvWidgetActionIntent.systemProtocols json -o - "$APPEX_ACTIONSDATA" 2>/dev/null \
  | grep -qE 'SessionStarting|LiveActivity'; then
  echo "error: NvWidgetActionIntent must not carry SessionStartingAction/LiveActivityIntent (forces main-app wake)" >&2
  exit 1
fi
if ! nm -gU "$APPEX_BUNDLE/NvWidgetsDemoExtension" | grep -q "nv_widget_provider_bootstrap"; then
  echo "error: NvWidgetsDemoExtension binary missing exported nv_widget_provider_bootstrap symbol" >&2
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
  <string>NV Widgets</string>
  <key>CFBundleExecutable</key>
  <string>NvWidgetsDemo</string>
  <key>CFBundleIdentifier</key>
  <string>io.github.nativeview.widgets-demo</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>NvWidgetsDemo</string>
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
  <key>NSSupportsLiveActivities</key>
  <true/>
  <key>NSSupportsLiveActivitiesFrequentUpdates</key>
  <true/>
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
  <string>NV Widgets</string>
  <key>CFBundleExecutable</key>
  <string>NvWidgetsDemoExtension</string>
  <key>CFBundleIdentifier</key>
  <string>io.github.nativeview.widgets-demo.widgets</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>NvWidgetsDemoExtension</string>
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
ENTITLEMENTS_PLIST="$META_TMP/NvWidgetsDemo.entitlements"
cat > "$ENTITLEMENTS_PLIST" <<'ENTITLEMENTS'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>com.apple.security.application-groups</key>
  <array>
    <string>group.io.github.nativeview.widgets-demo</string>
  </array>
</dict>
</plist>
ENTITLEMENTS
codesign --force --sign - --entitlements "$ENTITLEMENTS_PLIST" "$APPEX_BUNDLE"
codesign --force --sign - --entitlements "$ENTITLEMENTS_PLIST" "$APP_BUNDLE"

echo "Built iOS Simulator bundle: $APP_BUNDLE"
echo "  Embedded WidgetKit .appex: $APPEX_BUNDLE"
echo "  Extracted AppIntents metadata: $APPEX_BUNDLE/Metadata.appintents"
