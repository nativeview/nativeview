#!/usr/bin/env bash
# Run once when a worktree is created (registered as the T3 project's `runOnWorktreeCreate` script):
# seeds this worktree's own cargo target dir so its first build is mostly "Fresh", regenerates the
# gitignored ABI files (the workspace does not build without them) and gives the unchanged ones the
# seed's mtime. `scripts/worktree-setup.sh save` stores the current worktree's finished, clean debug
# build as the seed (docs/iteration-speed.md). The seed tool (`nv-repo seed`) builds into a target
# dir of its own: building it into this worktree's target before the restore would defeat the seed.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
tool_target="${NV_REPO_TOOL_TARGET:-$HOME/.cache/native-view-engine/repo-tool-target}"
CARGO_TARGET_DIR="$tool_target" cargo build --locked --quiet -p nativeview-repo-tools
seed() { "$tool_target/debug/nv-repo" seed "$@"; }
if [ "${1:-restore}" = save ]; then seed save; exit; fi
seed restore "${@:2}"
cargo run --locked -p nativeview-xtask -- codegen abi
seed sync
