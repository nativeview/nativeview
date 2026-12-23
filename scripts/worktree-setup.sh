#!/usr/bin/env bash
# Run once when a worktree is created (registered as the T3 project's `runOnWorktreeCreate` script):
# seeds this worktree's own cargo target dir so its first build is mostly "Fresh", regenerates the
# gitignored ABI files (the workspace does not build without them) and gives the unchanged ones the
# seed's mtime. `scripts/worktree-setup.sh save` stores the current worktree's finished, clean debug
# build as the seed; `scripts/worktree-setup.sh refresh` does that for the current `origin/main` in a
# checkout of its own, for a nightly job (docs/iteration-speed.md). The seed tool (`nv-repo seed`)
# builds into a target dir of its own: building it into this worktree's target before the restore
# would defeat the seed.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
# shellcheck source=scripts/lib/cargo.sh
source "scripts/lib/cargo.sh"
if [ "${1:-}" = refresh ]; then
  # A dedicated checkout, so no agent's edits reach the seed and its own target stays warm.
  checkout="${NV_SEED_WORKTREE:-$HOME/.cache/native-view-engine/seed-worktree}"
  # A full build writes tens of GB: never take the space that running builds need.
  need="${NV_SEED_MIN_FREE_GB:-100}"
  free="$(( $(df -Pk "$HOME" | awk 'NR == 2 { print $4 }') / 1048576 ))"
  if [ "$free" -lt "$need" ]; then
    echo "worktree-seed: $free GB free, a refresh needs $need GB; keeping the current seed" >&2
    exit 1
  fi
  git fetch --quiet origin main
  [ -e "$checkout/.git" ] || git worktree add --quiet --detach "$checkout" origin/main
  git -C "$checkout" checkout --quiet --detach origin/main
  cd "$checkout"
  nv_cargo run --locked -p nativeview-xtask -- codegen abi
  nv_cargo run --locked -p nativeview-xtask -- codegen specs
  # One crate that does not compile on main must not cost every worktree its seed: cargo records no
  # fingerprint for a failed unit, so the rest is still exact.
  nv_cargo test --locked --workspace --no-run --no-fail-fast ||
    echo "worktree-seed: main does not build completely; saving what does" >&2
  exec scripts/worktree-setup.sh save
fi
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
if seed xtask-fresh && "$xtask_bin" codegen abi && "$xtask_bin" codegen specs; then
  :
else
  nv_cargo run --locked -p nativeview-xtask -- codegen abi
  nv_cargo run --locked -p nativeview-xtask -- codegen specs
fi
seed sync

# Install the shared pre-commit Cargo.lock guard into the common git hooks dir without touching
# `core.hooksPath` (so existing hooks like `reference-transaction` stay active) and without
# symlinking into an ephemeral worktree.
git_common_dir="$(git rev-parse --git-common-dir 2>/dev/null || true)"
if [ -n "$git_common_dir" ] && [ -d "$git_common_dir/hooks" ]; then
  hook_dst="$git_common_dir/hooks/pre-commit"
  if [ ! -e "$hook_dst" ] || grep -q "native-view-engine pre-commit dispatcher" "$hook_dst" 2>/dev/null; then
    cat > "$hook_dst" <<'HOOK'
#!/usr/bin/env bash
# native-view-engine pre-commit dispatcher (managed by scripts/worktree-setup.sh)
set -euo pipefail
top="$(git rev-parse --show-toplevel 2>/dev/null || true)"
if [ -n "$top" ] && [ -x "$top/scripts/hooks/pre-commit" ]; then
  exec "$top/scripts/hooks/pre-commit" "$@"
fi
HOOK
    chmod +x "$hook_dst"
  fi
fi
