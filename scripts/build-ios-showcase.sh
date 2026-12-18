#!/usr/bin/env bash
# Shared standalone iOS Simulator .app builder for Apple SwiftUI module showcases.
# Builds the module's SwiftPM library scheme for iOS Simulator via xcodebuild,
# compiles and links the iOS SwiftUI entry point with swiftc, writes Info.plist,
# and ad-hoc signs the resulting .app bundle.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

PACKAGE_DIR=""
SCHEME=""
APP_NAME=""
DISPLAY_NAME=""
BUNDLE_ID=""
BUILD_DIR=""
IOS_MIN="16.0"
EXTRA_PLIST=""
ENTITLEMENTS=""
ENTITLEMENTS_SET=0
SKIP_CODEGEN="${NV_SKIP_CODEGEN:-0}"
SOURCES=()
INCLUDES=()
FRAMEWORKS=("SwiftUI" "UIKit" "Foundation")

usage() {
  cat >&2 <<'EOF'
Usage: scripts/build-ios-showcase.sh \
  --package-dir <path> --scheme <name> --source <file.swift> \
  --app-name <ExecName> --display-name <Label> --bundle-id <id> \
  --build-dir <dir> [--include <dir>...] [--framework <Name>...] \
  [--ios-min <ver>] [--extra-plist <xml>] [--entitlements <plist>] [--skip-codegen]
EOF
  exit 2
}

need_val() { [[ $# -ge 2 ]] || usage; }

while [[ $# -gt 0 ]]; do
  case "$1" in
    --package-dir) need_val "$@"; PACKAGE_DIR="$2"; shift 2 ;;
    --scheme) need_val "$@"; SCHEME="$2"; shift 2 ;;
    --source) need_val "$@"; SOURCES+=("$2"); shift 2 ;;
    --app-name) need_val "$@"; APP_NAME="$2"; shift 2 ;;
    --display-name) need_val "$@"; DISPLAY_NAME="$2"; shift 2 ;;
    --bundle-id) need_val "$@"; BUNDLE_ID="$2"; shift 2 ;;
    --build-dir) need_val "$@"; BUILD_DIR="$2"; shift 2 ;;
    --include) need_val "$@"; INCLUDES+=("$2"); shift 2 ;;
    --framework) need_val "$@"; FRAMEWORKS+=("$2"); shift 2 ;;
    --ios-min) need_val "$@"; IOS_MIN="$2"; shift 2 ;;
    --extra-plist) need_val "$@"; EXTRA_PLIST="$2"; shift 2 ;;
    --entitlements)
      need_val "$@"
      if [[ -z "$2" ]]; then
        echo "error: --entitlements requires a non-empty file path" >&2
        exit 2
      fi
      ENTITLEMENTS="$2"
      ENTITLEMENTS_SET=1
      shift 2
      ;;
    --skip-codegen) SKIP_CODEGEN=1; shift ;;
    -h|--help) usage ;;
    *) echo "error: unknown argument: $1" >&2; usage ;;
  esac
done

if [[ -z "$PACKAGE_DIR" || -z "$SCHEME" || -z "$APP_NAME" || -z "$DISPLAY_NAME" || -z "$BUNDLE_ID" || -z "$BUILD_DIR" || "${#SOURCES[@]}" -eq 0 ]]; then
  usage
fi

if [[ "$ENTITLEMENTS_SET" == "1" ]]; then
  if [[ ! -f "$ENTITLEMENTS" ]]; then
    echo "error: entitlements file not found: $ENTITLEMENTS" >&2
    exit 2
  fi
  ENTITLEMENTS_DIR="$(cd "$(dirname "$ENTITLEMENTS")" && pwd)"
  ENTITLEMENTS="${ENTITLEMENTS_DIR}/$(basename "$ENTITLEMENTS")"
  if ! plutil -lint -s "$ENTITLEMENTS"; then
    echo "error: invalid entitlements plist: $ENTITLEMENTS" >&2
    plutil -lint "$ENTITLEMENTS" >&2 || true
    exit 2
  fi
fi

SIM_ARCH="${NV_IOS_SIM_ARCH:-$(uname -m)}"
case "$SIM_ARCH" in
  arm64|x86_64) ;;
  *)
    echo "error: unsupported iOS Simulator architecture: $SIM_ARCH (expected arm64 or x86_64)" >&2
    exit 2
    ;;
esac
TARGET_TRIPLE="${SIM_ARCH}-apple-ios${IOS_MIN}-simulator"

mkdir -p "$BUILD_DIR"
BUILD_DIR="$(cd "$BUILD_DIR" && pwd)"
DERIVED_DATA="$BUILD_DIR/DerivedData"
APP_BUNDLE="$BUILD_DIR/${APP_NAME}.app"

if [[ "$SKIP_CODEGEN" != "1" ]]; then
  echo "==> [1/4] Verifying / generating NV ABI & Swift bindings..."
  if [[ "${NV_CODEGEN_CHECK:-0}" == "1" ]]; then
    (cd "$REPO_ROOT" && RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --locked -q -p nativeview-xtask -- codegen abi --check >/dev/null)
    node "$REPO_ROOT/scripts/lib/verify-spec-stamp.mjs" --check --leaf apple "$PACKAGE_DIR"
  else
    (cd "$REPO_ROOT" && RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --locked -q -p nativeview-xtask -- codegen abi >/dev/null)
    if command -v node >/dev/null 2>&1 && [[ -f "$REPO_ROOT/scripts/lib/verify-spec-stamp.mjs" ]]; then
      node "$REPO_ROOT/scripts/lib/verify-spec-stamp.mjs" --leaf apple "$PACKAGE_DIR"
    else
      (cd "$REPO_ROOT" && RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --locked -q -p nativeview-xtask -- codegen specs >/dev/null)
    fi
  fi
else
  echo "==> [1/4] Skipping NV ABI codegen (NV_SKIP_CODEGEN=1)..."
fi

echo "==> [2/4] Building ${SCHEME} for iOS Simulator (${SIM_ARCH})..."
rm -rf "$APP_BUNDLE"
mkdir -p "$BUILD_DIR" "$APP_BUNDLE"
XCODE_LOG="$BUILD_DIR/xcodebuild.log"
if ! (
  cd "$PACKAGE_DIR"
  xcodebuild build \
    -scheme "$SCHEME" \
    -destination 'generic/platform=iOS Simulator' \
    -derivedDataPath "$DERIVED_DATA" \
    ARCHS="$SIM_ARCH" \
    ONLY_ACTIVE_ARCH=YES \
    CODE_SIGNING_ALLOWED=NO \
    OTHER_SWIFT_FLAGS='$(inherited) -warnings-as-errors' \
    >"$XCODE_LOG" 2>&1
); then
  cat "$XCODE_LOG" >&2
  exit 1
fi
rm -f "$XCODE_LOG"

PRODUCTS_DIR="$DERIVED_DATA/Build/Products/Debug-iphonesimulator"
GEN_MODULE_MAPS="$DERIVED_DATA/Build/Intermediates.noindex/GeneratedModuleMaps-iphonesimulator"
SDK_PATH="$(xcrun --sdk iphonesimulator --show-sdk-path)"

SWIFT_OBJ_LIBS=()
while IFS= read -r -d '' lib; do
  SWIFT_OBJ_LIBS+=("$lib")
done < <(find "$PRODUCTS_DIR" -maxdepth 2 \( -name "*.o" -o -name "lib*.a" \) ! -name "*Tests*" -print0)

MODULE_MAP_FLAGS=()
if [[ -d "$GEN_MODULE_MAPS" ]]; then
  MODULE_MAP_FLAGS+=(-I "$GEN_MODULE_MAPS")
  while IFS= read -r -d '' mmap; do
    MODULE_MAP_FLAGS+=(-Xcc "-fmodule-map-file=$mmap")
  done < <(find "$GEN_MODULE_MAPS" -maxdepth 1 -name "*.modulemap" -print0)
fi

if [[ "${#SWIFT_OBJ_LIBS[@]}" -eq 0 ]]; then
  echo "error: no compiled Swift/ObjC products found under $PRODUCTS_DIR" >&2
  exit 1
fi

INCLUDE_FLAGS=(-I "$REPO_ROOT/packages/core/host-swift/Sources/CNvAbi/include")
for inc in ${INCLUDES[@]+"${INCLUDES[@]}"}; do
  INCLUDE_FLAGS+=(-I "$inc")
done

FRAMEWORK_FLAGS=()
for fw in ${FRAMEWORKS[@]+"${FRAMEWORKS[@]}"}; do
  FRAMEWORK_FLAGS+=(-framework "$fw")
done

echo "==> [3/4] Compiling & linking ${APP_NAME}.app (${TARGET_TRIPLE})..."
xcrun --sdk iphonesimulator swiftc \
  -sdk "$SDK_PATH" \
  -target "$TARGET_TRIPLE" \
  -swift-version 6 \
  -warnings-as-errors \
  -I "$PRODUCTS_DIR" \
  -I "$PRODUCTS_DIR/include" \
  "${INCLUDE_FLAGS[@]}" \
  ${MODULE_MAP_FLAGS[@]+"${MODULE_MAP_FLAGS[@]}"} \
  -L "$PRODUCTS_DIR" \
  -L "$PRODUCTS_DIR/PackageFrameworks" \
  -module-name "$APP_NAME" \
  -parse-as-library \
  "${SOURCES[@]}" \
  "${SWIFT_OBJ_LIBS[@]}" \
  "${FRAMEWORK_FLAGS[@]}" \
  -o "$APP_BUNDLE/$APP_NAME"

echo "==> [4/4] Writing Info.plist & ad-hoc signing..."
cat > "$APP_BUNDLE/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>${DISPLAY_NAME}</string>
  <key>CFBundleExecutable</key>
  <string>${APP_NAME}</string>
  <key>CFBundleIdentifier</key>
  <string>${BUNDLE_ID}</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>${APP_NAME}</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>0.1.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>LSRequiresIPhoneOS</key>
  <true/>
  <key>MinimumOSVersion</key>
  <string>${IOS_MIN}</string>
  <key>UIDeviceFamily</key>
  <array><integer>1</integer><integer>2</integer></array>
  <key>UILaunchScreen</key>
  <dict/>${EXTRA_PLIST:+
${EXTRA_PLIST}}
</dict>
</plist>
PLIST

CODESIGN_FLAGS=(--force --sign -)
if [[ -n "$ENTITLEMENTS" ]]; then
  CODESIGN_FLAGS+=(--entitlements "$ENTITLEMENTS")
fi
codesign "${CODESIGN_FLAGS[@]}" "$APP_BUNDLE"
echo "Built iOS Simulator bundle: $APP_BUNDLE"
