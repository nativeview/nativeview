#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
EXAMPLE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$EXAMPLE_DIR/../../../.." && pwd)"

exec "$REPO_ROOT/scripts/build-ios-showcase.sh" \
  --package-dir "$EXAMPLE_DIR/macos" \
  --scheme ShowcaseKit \
  --source "$SCRIPT_DIR/Sources/App.swift" \
  --app-name NvSecureStoreShowcase \
  --display-name "NV SecureStore" \
  --bundle-id "io.github.nativeview.secure-store-showcase" \
  --build-dir "${NV_SECURE_STORE_IOS_BUILD_DIR:-$SCRIPT_DIR/build}" \
  --include "$REPO_ROOT/packages/modules/secure-store/apple/Sources/SecureStoreHybridAbi/include" \
  --include "$REPO_ROOT/packages/modules/secure-store/apple/Sources/NativeViewSecureStoreAppleCore/include" \
  --framework Security \
  --entitlements "$SCRIPT_DIR/entitlements.plist"
