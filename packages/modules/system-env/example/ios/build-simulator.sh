#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
EXAMPLE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$EXAMPLE_DIR/../../../.." && pwd)"

exec "$REPO_ROOT/scripts/build-ios-showcase.sh" \
  --package-dir "$EXAMPLE_DIR/macos" \
  --scheme ShowcaseUI \
  --source "$SCRIPT_DIR/Sources/App.swift" \
  --app-name NvSystemEnvShowcase \
  --display-name "NV SystemEnv" \
  --bundle-id "io.github.nativeview.system-env-showcase" \
  --build-dir "${NV_SYSTEM_ENV_IOS_BUILD_DIR:-$SCRIPT_DIR/build}" \
  --include "$REPO_ROOT/packages/modules/system-env/apple/Sources/SystemEnvHybridAbi/include" \
  --include "$REPO_ROOT/packages/modules/system-env/apple/Sources/NativeViewSystemEnvAppleCore/include"
