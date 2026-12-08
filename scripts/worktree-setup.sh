#!/usr/bin/env bash
# Run once when a worktree is created (registered as the T3 project's `runOnWorktreeCreate` script):
# seeds this worktree's own cargo target dir so its first build is mostly "Fresh", regenerates the
# gitignored ABI files (the workspace does not build without them) and gives the unchanged ones the
# seed's mtime. `scripts/worktree-setup.sh save` stores the current worktree's finished, clean debug
# build as the seed (docs/iteration-speed.md). The seed tool (`nv-repo seed`) builds into a target
# dir of its own: building it into this worktree's target before the restore would defeat the seed.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
# shellcheck source=scripts/lib/cargo.sh
source "scripts/lib/cargo.sh"
tool_target="${NV_REPO_TOOL_TARGET:-$HOME/.cache/native-view-engine/repo-tool-target}"
CARGO_TARGET_DIR="$tool_target" nv_cargo build --locked --quiet -p nativeview-repo-tools
seed() { "$tool_target/debug/nv-repo" seed "$@"; }
if [ "${1:-restore}" = save ]; then seed save; exit; fi
seed restore "${@:2}"

# Remote kache cache setup & optional S3 CDN pull (non-fatal if offline).
# Auto-configures the $0 public read-only GHCR OCI cache when no remote is configured yet.
# Respects `NV_SKIP_KACHE_SYNC=1`, `NV_NO_REMOTE_CACHE=1`, and kache v2.5.0 semantics where
# explicitly empty `KACHE_S3_BUCKET=""` disables remote cache.
# Only runs `kache sync --pull` for S3 remotes (OCI fetches exact cache keys on demand in O(1)).
if [ "${NV_SKIP_KACHE_SYNC:-0}" != "1" ] && [ "${NV_NO_REMOTE_CACHE:-0}" != "1" ] && command -v kache >/dev/null 2>&1; then
  if [ "${KACHE_S3_BUCKET+set}" != "set" ] || [ -n "${KACHE_S3_BUCKET}" ]; then
    remote_type="$(kache config get cache.remote.type 2>/dev/null | tr -d '[:space:]' || true)"
    if [ -z "${remote_type}" ] && kache config get cache.remote.bucket >/dev/null 2>&1; then
      remote_type="s3"
    fi
    if [ -z "${KACHE_S3_BUCKET:-}" ] && [ -z "${KACHE_S3_ENDPOINT:-}" ] && [ -z "${remote_type}" ]; then
      kache config set --global cache.remote_readonly true >/dev/null 2>&1 || true
      kache config set --global cache.remote.type '"oci"' >/dev/null 2>&1 || true
      kache config set --global cache.remote.repository '"ghcr.io/nativeview/kache-cache"' >/dev/null 2>&1 || true
      kache config set --global cache.remote.prefix '"nativeview/v1"' >/dev/null 2>&1 || true
      remote_type="oci"
    fi
    if [ "${remote_type}" = "s3" ] || [ -n "${KACHE_S3_BUCKET:-}" ] || [ -n "${KACHE_S3_ENDPOINT:-}" ]; then
      kache sync --pull --workspace --allow-partial >/dev/null 2>&1 || true
    fi
  fi
fi

# Fast path: when the seeded `nativeview-xtask` binary is present and none of its tracked codegen
# inputs changed since the seed, run it directly instead of invoking `cargo run` (which previously
# took ~2-3 min and dirtied `nativeview-abi`'s fingerprint before `seed sync`).
target_dir="${CARGO_TARGET_DIR:-$PWD/target}"
xtask_bin="$target_dir/debug/nativeview-xtask"
if seed xtask-fresh && "$xtask_bin" codegen abi; then
  :
else
  nv_cargo run --locked -p nativeview-xtask -- codegen abi
fi
seed sync
