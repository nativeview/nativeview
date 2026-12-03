#!/usr/bin/env bash
set -euo pipefail

export RUSTC_WRAPPER=""
export CARGO_INCREMENTAL=0

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
EXAMPLE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$EXAMPLE_DIR/../../../.." && pwd)"

DEBUG=0
RUN=0

usage() {
  cat <<'EOF'
Usage: ./packages/modules/camera/example/macos/build-macos.sh [--debug] [--run]

Builds libnve_camera_demo.dylib + nve_macos_shell (-DNVE_ENABLE_CAMERA=ON), packages
macos/build/NveCameraDemo.app with NSCameraUsageDescription / NSMicrophoneUsageDescription
and camera/audio entitlements, ad-hoc signs it, and validates with plutil -lint and
codesign --verify --deep --strict.
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --debug) DEBUG=1; shift ;;
    --run) RUN=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "error: unknown option '$1'" >&2; usage >&2; exit 2 ;;
  esac
done

PROFILE_DIR="release"
CARGO_PROFILE_ARGS=(--release)
CMAKE_BUILD_TYPE="Release"
if [[ "$DEBUG" -eq 1 ]]; then
  PROFILE_DIR="debug"
  CARGO_PROFILE_ARGS=()
  CMAKE_BUILD_TYPE="Debug"
fi

BUILD_DIR="$SCRIPT_DIR/build"
CMAKE_BUILD_DIR="$BUILD_DIR/cmake-macos"
APP_BUNDLE="$BUILD_DIR/NveCameraDemo.app"
CONTENTS_DIR="$APP_BUNDLE/Contents"
MACOS_DIR="$CONTENTS_DIR/MacOS"
FRAMEWORKS_DIR="$CONTENTS_DIR/Frameworks"
ENTITLEMENTS="$SCRIPT_DIR/entitlements.plist"

mkdir -p "$BUILD_DIR"

EXAMPLE_TARGET_DIR="${CARGO_TARGET_DIR:-$EXAMPLE_DIR/target}"

echo "==> [1/4] Building libnve_camera_demo.dylib ($PROFILE_DIR)..."
cargo build --manifest-path "$EXAMPLE_DIR/Cargo.toml" --lib "${CARGO_PROFILE_ARGS[@]}"

DEMO_DYLIB="$EXAMPLE_TARGET_DIR/$PROFILE_DIR/libnve_camera_demo.dylib"
if [[ ! -f "$DEMO_DYLIB" ]]; then
  echo "error: expected dylib not found at $DEMO_DYLIB" >&2
  exit 1
fi

echo "==> [2/4] Generating ABI headers & building nve_macos_shell (-DNVE_ENABLE_CAMERA=ON, $CMAKE_BUILD_TYPE)..."
(cd "$REPO_ROOT" && cargo run --locked -q -p nve-cli -- codegen abi)

CMAKE_GEN_ARGS=()
if command -v ninja >/dev/null 2>&1; then
  CMAKE_GEN_ARGS=(-G Ninja)
fi

cmake -S "$REPO_ROOT/hosts/macos-shell" -B "$CMAKE_BUILD_DIR" "${CMAKE_GEN_ARGS[@]}" \
  -DCMAKE_BUILD_TYPE="$CMAKE_BUILD_TYPE" \
  -DNVE_HOST_SANITIZE=OFF \
  -DNVE_ENABLE_CAMERA=ON
cmake --build "$CMAKE_BUILD_DIR" --target nve_macos_shell

SHELL_BIN="$CMAKE_BUILD_DIR/nve_macos_shell"
if [[ ! -x "$SHELL_BIN" ]]; then
  echo "error: expected nve_macos_shell binary not found at $SHELL_BIN" >&2
  exit 1
fi

echo "==> [3/4] Assembling $APP_BUNDLE..."
rm -rf "$APP_BUNDLE"
mkdir -p "$MACOS_DIR" "$FRAMEWORKS_DIR"

cat > "$CONTENTS_DIR/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>NVE Camera Demo</string>
  <key>CFBundleExecutable</key>
  <string>NveCameraDemo</string>
  <key>CFBundleIdentifier</key>
  <string>dev.nve.camera.demo</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>NVE Camera Demo</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>0.1.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>LSMinimumSystemVersion</key>
  <string>13.0</string>
  <key>NSCameraUsageDescription</key>
  <string>NVE Camera Demo accesses the camera for live preview, still photo capture, and video recording.</string>
  <key>NSMicrophoneUsageDescription</key>
  <string>NVE Camera Demo accesses the microphone when recording video with audio enabled.</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSSupportsAutomaticTermination</key>
  <false/>
</dict>
</plist>
PLIST

cp -f "$SHELL_BIN" "$MACOS_DIR/nve_macos_shell"
chmod +x "$MACOS_DIR/nve_macos_shell"
cp -f "$DEMO_DYLIB" "$FRAMEWORKS_DIR/libnve_camera_demo.dylib"
chmod u+w "$FRAMEWORKS_DIR/libnve_camera_demo.dylib"
install_name_tool -id "@rpath/libnve_camera_demo.dylib" "$FRAMEWORKS_DIR/libnve_camera_demo.dylib"

cat > "$MACOS_DIR/NveCameraDemo" <<'LAUNCHER'
#!/usr/bin/env bash
set -euo pipefail
MACOS_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec "$MACOS_DIR/nve_macos_shell" \
  --dylib "$MACOS_DIR/../Frameworks/libnve_camera_demo.dylib" \
  "$@"
LAUNCHER
chmod +x "$MACOS_DIR/NveCameraDemo"

echo "==> [4/4] Ad-hoc signing & validating $APP_BUNDLE..."
plutil -lint "$CONTENTS_DIR/Info.plist"
plutil -lint "$ENTITLEMENTS"
codesign --force --sign - "$FRAMEWORKS_DIR/libnve_camera_demo.dylib"
codesign --force --sign - --identifier dev.nve.camera.demo --entitlements "$ENTITLEMENTS" "$MACOS_DIR/nve_macos_shell"
codesign --force --sign - --identifier dev.nve.camera.demo --entitlements "$ENTITLEMENTS" "$APP_BUNDLE"
codesign --verify --deep --strict "$APP_BUNDLE"

echo "==> Ready: $APP_BUNDLE"
if [[ "$RUN" -eq 1 ]]; then
  open "$APP_BUNDLE"
fi
