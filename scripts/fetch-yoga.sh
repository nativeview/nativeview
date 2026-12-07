#!/usr/bin/env bash
set -euo pipefail

# Deterministic fetcher for the pinned facebook/yoga C++20 sources used by
# `packages/modules/layout-yoga`. Prints the `RN_REACT_COMMON_DIR` path on stdout
# (a directory containing `yoga/yoga/Yoga.h`).

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REV_FILE="$REPO_ROOT/packages/modules/layout-yoga/yoga-rev.txt"
YOGA_REPO="${NV_YOGA_REPO:-https://github.com/facebook/yoga.git}"
YOGA_REV="$(tr -d '[:space:]' < "$REV_FILE")"

if [ -z "$YOGA_REV" ]; then
  echo "error: empty Yoga revision in $REV_FILE" >&2
  exit 1
fi

if [ -n "${RN_REACT_COMMON_DIR:-}" ] && [ -f "$RN_REACT_COMMON_DIR/yoga/yoga/Yoga.h" ]; then
  printf '%s\n' "$RN_REACT_COMMON_DIR"
  exit 0
fi

CACHE_BASE="${NV_YOGA_CACHE_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/native-view-engine/yoga}"
TARGET_DIR="$CACHE_BASE/$YOGA_REV"
READY_FILE="$TARGET_DIR/.ready"

if [ -f "$READY_FILE" ] && [ -f "$TARGET_DIR/yoga/yoga/Yoga.h" ]; then
  printf '%s\n' "$TARGET_DIR"
  exit 0
fi

mkdir -p "$CACHE_BASE"
TMP_DIR="$(mktemp -d "$CACHE_BASE/.fetch.${YOGA_REV}.XXXXXX")"
cleanup() {
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT

mkdir -p "$TMP_DIR/yoga"
git init -q "$TMP_DIR/yoga"
git -C "$TMP_DIR/yoga" fetch -q --depth 1 "$YOGA_REPO" "$YOGA_REV"
git -C "$TMP_DIR/yoga" checkout -q FETCH_HEAD

GOT_REV="$(git -C "$TMP_DIR/yoga" rev-parse HEAD)"
if [ "$GOT_REV" != "$YOGA_REV" ]; then
  echo "error: fetched Yoga rev '$GOT_REV' does not match pinned '$YOGA_REV'" >&2
  exit 1
fi
if [ ! -f "$TMP_DIR/yoga/yoga/Yoga.h" ]; then
  echo "error: fetched Yoga tree missing yoga/yoga/Yoga.h" >&2
  exit 1
fi

# Strip git metadata so the cached source tree is compact and deterministic.
rm -rf "$TMP_DIR/yoga/.git"
printf '%s\n' "$YOGA_REV" > "$TMP_DIR/.ready"

if mv "$TMP_DIR" "$TARGET_DIR" 2>/dev/null; then
  trap - EXIT
elif [ -f "$READY_FILE" ] && [ -f "$TARGET_DIR/yoga/yoga/Yoga.h" ]; then
  # Another process won the race and populated the exact same pinned rev.
  :
else
  rm -rf "$TARGET_DIR"
  mv "$TMP_DIR" "$TARGET_DIR"
  trap - EXIT
fi

printf '%s\n' "$TARGET_DIR"
