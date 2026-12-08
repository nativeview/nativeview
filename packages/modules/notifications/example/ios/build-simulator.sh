#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
EXAMPLE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$EXAMPLE_DIR/../../../.." && pwd)"

exec "$REPO_ROOT/scripts/build-ios-showcase.sh" \
  --package-dir "$EXAMPLE_DIR/macos" \
  --scheme ShowcaseKit \
  --source "$SCRIPT_DIR/Sources/App.swift" \
  --app-name NvNotificationsShowcase \
  --display-name "NV Notifications" \
  --bundle-id "io.github.nativeview.notifications-showcase" \
  --build-dir "${NV_NOTIFICATIONS_IOS_BUILD_DIR:-$SCRIPT_DIR/build}" \
  --include "$REPO_ROOT/packages/modules/notifications/apple/Sources/NotificationsHybridAbi/include" \
  --include "$REPO_ROOT/packages/modules/notifications/apple/Sources/NativeViewNotificationsAppleCore/include" \
  --include "$REPO_ROOT/packages/modules/notifications/cxx/include" \
  --framework UserNotifications
