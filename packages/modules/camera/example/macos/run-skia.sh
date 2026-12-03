#!/usr/bin/env bash
set -euo pipefail

export RUSTC_WRAPPER=""
export CARGO_INCREMENTAL=0

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
EXAMPLE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$EXAMPLE_DIR/../../../.." && pwd)"

DEBUG=0
BUILD_ONLY=0
EXTRA_ARGS=()

usage() {
  cat <<'EOF'
Usage: ./packages/modules/camera/example/macos/run-skia.sh [--debug] [--build-only] [-- <skia-shell args>]

Builds libnve_camera_demo.dylib + nve-skia-shell, packages macos/build/NveCameraDemoSkia.app
with NSCameraUsageDescription / NSMicrophoneUsageDescription and camera/audio entitlements so
macOS TCC allows live Metal zero-copy CVPixelBuffer camera capture, signs & validates it, and
launches it unless --build-only is passed.
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --debug) DEBUG=1; shift ;;
    --build-only) BUILD_ONLY=1; shift ;;
    -h|--help) usage; exit 0 ;;
    --) shift; EXTRA_ARGS+=("$@"); break ;;
    *) EXTRA_ARGS+=("$1"); shift ;;
  esac
done

PROFILE_DIR="release"
CARGO_PROFILE_ARGS=(--release)
if [[ "$DEBUG" -eq 1 ]]; then
  PROFILE_DIR="debug"
  CARGO_PROFILE_ARGS=()
fi

BUILD_DIR="$SCRIPT_DIR/build"
APP_BUNDLE="$BUILD_DIR/NveCameraDemoSkia.app"
CONTENTS_DIR="$APP_BUNDLE/Contents"
MACOS_DIR="$CONTENTS_DIR/MacOS"
FRAMEWORKS_DIR="$CONTENTS_DIR/Frameworks"
ENTITLEMENTS="$SCRIPT_DIR/entitlements.plist"

EXAMPLE_TARGET_DIR="${CARGO_TARGET_DIR:-$EXAMPLE_DIR/target}"

echo "==> [1/4] Building libnve_camera_demo.dylib ($PROFILE_DIR)..."
cargo build --manifest-path "$EXAMPLE_DIR/Cargo.toml" --lib "${CARGO_PROFILE_ARGS[@]}"

DEMO_DYLIB="$EXAMPLE_TARGET_DIR/$PROFILE_DIR/libnve_camera_demo.dylib"
if [[ ! -f "$DEMO_DYLIB" ]]; then
  echo "error: expected dylib not found at $DEMO_DYLIB" >&2
  exit 1
fi

echo "==> [2/4] Building nve-skia-shell ($PROFILE_DIR)..."
(cd "$REPO_ROOT" && cargo build --locked -p nve-skia-shell "${CARGO_PROFILE_ARGS[@]}")

SKIA_BIN="${CARGO_TARGET_DIR:-$REPO_ROOT/target}/$PROFILE_DIR/nve-skia-shell"
if [[ ! -x "$SKIA_BIN" ]]; then
  echo "error: expected nve-skia-shell binary not found at $SKIA_BIN" >&2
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
  <string>NVE Camera Demo (Skia)</string>
  <key>CFBundleExecutable</key>
  <string>NveCameraDemoSkia</string>
  <key>CFBundleIdentifier</key>
  <string>dev.nve.camera.demo.skia</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>NVE Camera Demo Skia</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>0.1.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>LSMinimumSystemVersion</key>
  <string>13.0</string>
  <key>NSCameraUsageDescription</key>
  <string>NVE Camera Demo (Skia Metal) accesses the camera for zero-copy CVPixelBuffer preview, photo capture, and video recording.</string>
  <key>NSMicrophoneUsageDescription</key>
  <string>NVE Camera Demo (Skia Metal) accesses the microphone when recording video with audio enabled.</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSSupportsAutomaticTermination</key>
  <false/>
</dict>
</plist>
PLIST

cp -f "$SKIA_BIN" "$MACOS_DIR/nve-skia-shell"
chmod +x "$MACOS_DIR/nve-skia-shell"
cp -f "$DEMO_DYLIB" "$FRAMEWORKS_DIR/libnve_camera_demo.dylib"
chmod u+w "$FRAMEWORKS_DIR/libnve_camera_demo.dylib"
install_name_tool -id "@rpath/libnve_camera_demo.dylib" "$FRAMEWORKS_DIR/libnve_camera_demo.dylib"

cat > "$MACOS_DIR/NveCameraDemoSkia" <<'LAUNCHER'
#!/usr/bin/env bash
set -euo pipefail
MACOS_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
FILTERED_ARGS=()
for arg in "$@"; do
  case "$arg" in
    -psn_*) ;;
    *) FILTERED_ARGS+=("$arg") ;;
  esac
done
exec "$MACOS_DIR/nve-skia-shell" \
  --dylib "$MACOS_DIR/../Frameworks/libnve_camera_demo.dylib" \
  --no-ws \
  --width 920 \
  --height 860 \
  ${FILTERED_ARGS[@]+"${FILTERED_ARGS[@]}"}
LAUNCHER
chmod +x "$MACOS_DIR/NveCameraDemoSkia"

echo "==> [4/4] Ad-hoc signing & validating $APP_BUNDLE..."
plutil -lint "$CONTENTS_DIR/Info.plist"
plutil -lint "$ENTITLEMENTS"
codesign --force --sign - "$FRAMEWORKS_DIR/libnve_camera_demo.dylib"
codesign --force --sign - --identifier dev.nve.camera.demo.skia --entitlements "$ENTITLEMENTS" "$MACOS_DIR/nve-skia-shell"
codesign --force --sign - --identifier dev.nve.camera.demo.skia --entitlements "$ENTITLEMENTS" "$APP_BUNDLE"
codesign --verify --deep --strict "$APP_BUNDLE"

echo "==> Ready: $APP_BUNDLE"
if [[ "$BUILD_ONLY" -eq 1 ]]; then
  exit 0
fi

if [[ "${#EXTRA_ARGS[@]}" -gt 0 ]]; then
  open "$APP_BUNDLE" --args "${EXTRA_ARGS[@]}"
else
  open "$APP_BUNDLE"
fi
