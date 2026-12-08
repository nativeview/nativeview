#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
EXAMPLE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$EXAMPLE_DIR/../../../.." && pwd)"

exec "$REPO_ROOT/scripts/build-ios-showcase.sh" \
  --package-dir "$EXAMPLE_DIR/macos" \
  --scheme ShowcaseKit \
  --source "$SCRIPT_DIR/Sources/App.swift" \
  --app-name NvFilesystemShowcase \
  --display-name "NV Filesystem" \
  --bundle-id "io.github.nativeview.filesystem-showcase" \
  --build-dir "${NV_FILESYSTEM_IOS_BUILD_DIR:-$SCRIPT_DIR/build}" \
  --include "$REPO_ROOT/packages/modules/filesystem/apple/Sources/FilesystemHybridAbi/include" \
  --include "$REPO_ROOT/packages/modules/filesystem/apple/Sources/NativeViewFilesystemAppleCore/include" \
  --framework UniformTypeIdentifiers
