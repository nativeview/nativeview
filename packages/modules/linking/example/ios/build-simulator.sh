#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
EXAMPLE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$EXAMPLE_DIR/../../../.." && pwd)"

EXTRA_PLIST="$(cat <<'PLIST'
  <key>CFBundleURLTypes</key>
  <array>
    <dict>
      <key>CFBundleURLName</key>
      <string>io.github.nativeview.linking-showcase</string>
      <key>CFBundleURLSchemes</key>
      <array>
        <string>nvdemo</string>
        <string>nv</string>
      </array>
    </dict>
  </array>
  <key>LSApplicationQueriesSchemes</key>
  <array>
    <string>https</string>
    <string>http</string>
    <string>mailto</string>
    <string>nvdemo</string>
    <string>nv</string>
  </array>
PLIST
)"

exec "$REPO_ROOT/scripts/build-ios-showcase.sh" \
  --package-dir "$EXAMPLE_DIR/macos" \
  --scheme ShowcaseKit \
  --source "$SCRIPT_DIR/Sources/App.swift" \
  --app-name NvLinkingShowcase \
  --display-name "NV Linking" \
  --bundle-id "io.github.nativeview.linking-showcase" \
  --build-dir "${NV_LINKING_IOS_BUILD_DIR:-$SCRIPT_DIR/build}" \
  --include "$REPO_ROOT/packages/modules/linking/apple/Sources/LinkingHybridAbi/include" \
  --include "$REPO_ROOT/packages/modules/linking/apple/Sources/NativeViewLinkingAppleCore/include" \
  --include "$REPO_ROOT/packages/modules/linking/cxx/include" \
  --extra-plist "$EXTRA_PLIST"
