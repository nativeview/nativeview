#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
EXAMPLE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$EXAMPLE_DIR/../../../.." && pwd)"

exec "$REPO_ROOT/scripts/build-ios-showcase.sh" \
  --package-dir "$EXAMPLE_DIR/macos" \
  --scheme ShowcaseKit \
  --source "$SCRIPT_DIR/Sources/App.swift" \
  --app-name NvWebViewShowcase \
  --display-name "NV WebView" \
  --bundle-id "io.github.nativeview.webview-showcase" \
  --build-dir "${NV_WEBVIEW_IOS_BUILD_DIR:-$SCRIPT_DIR/build}" \
  --include "$REPO_ROOT/packages/modules/webview/apple/Sources/WebViewHybridAbi/include" \
  --include "$REPO_ROOT/packages/modules/webview/apple/Sources/NativeViewWebViewAppleCore/include" \
  --framework WebKit
