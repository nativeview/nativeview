#!/usr/bin/env bash
# Run once when a worktree is created (registered as the T3 project's `runOnWorktreeCreate` script):
# seeds this worktree's own cargo target dir so its first build is mostly "Fresh", regenerates the
# gitignored ABI files (the gate would anyway; the workspace does not build without them) and gives
# the unchanged ones the seed's mtime. `scripts/worktree-setup.sh save` stores the current
# worktree's finished, clean debug build as the seed (docs/iteration-speed.md).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
seed() { python3 scripts/worktree_seed.py "$@"; }
if [ "${1:-restore}" = save ]; then seed save; exit; fi
seed restore "${@:2}"
cargo run --locked -p nativeview-xtask -- codegen abi
seed sync
