# shellcheck shell=bash
# Stage result cache and load-aware job limits for `scripts/check-all.sh` (sourced after
# `scripts/check-select.sh`; it owns `REPO_ROOT`, `BUILD_ROOT`, `CARGO_TARGET_ROOT`, `QUICK_MODE`).
#
# A stage that passed is recorded under its fingerprint: the git tree of the whole worktree
# (tracked + untracked, non-ignored, uncommitted content included), the toolchain, the build
# environment, the gate mode and the stage name. A later run with the same fingerprint reports it
# as `PASS (cached)` without running it; any changed byte re-runs it. Fingerprints are recorded at
# the end of the gate, and only when the worktree did not change while the gate ran. `--no-cache`
# runs every stage.

USE_CACHE=1
CACHE_DIR="$CARGO_TARGET_ROOT/nv-check-cache"
TREE_SNAPSHOT=""
ENV_FINGERPRINT=""
PENDING_GREEN=()

# The worktree as a git tree object (written into the object store, so later runs can diff
# against it): a scratch copy of the index plus `add -A`, which re-hashes only stat-dirty files.
worktree_tree() {
  local index
  index="$BUILD_ROOT/snapshot.index.$$"
  cp "$(git -C "$REPO_ROOT" rev-parse --path-format=absolute --git-path index)" "$index" 2>/dev/null || rm -f "$index"
  GIT_INDEX_FILE="$index" git -C "$REPO_ROOT" add -A >/dev/null 2>&1 &&
    GIT_INDEX_FILE="$index" git -C "$REPO_ROOT" write-tree
  local rc=$?
  rm -f "$index"
  return "$rc"
}

# Real path + size + mtime of each tool binary (Homebrew / SDK upgrades replace the file or the
# versioned path), `rustc -vV` (rustup proxies never change), the Xcode in use, and the build env.
env_fingerprint() {
  local tool path
  for tool in cc c++ clang cmake ninja node npm ast-grep cargo-deny cargo-nextest python3 swift javac java dart flutter gradle; do
    path="$(command -v "$tool" 2>/dev/null)" || continue
    path="$(realpath "$path" 2>/dev/null || echo "$path")"
    printf '%s %s\n' "$tool" "$(ls -lLn "$path" 2>/dev/null | awk '{print $5, $6, $7, $8, $9}')"
  done
  rustc -vV 2>/dev/null
  rustup target list --installed 2>/dev/null
  if command -v xcode-select >/dev/null 2>&1; then
    xcode-select -p 2>/dev/null
    ls -lLn "$(xcode-select -p 2>/dev/null)/../Info.plist" 2>/dev/null | awk '{print $5, $6, $7, $8}'
  fi
  uname -sm
  env | grep -E '^(CI|NV_[A-Z0-9_]*|RUSTFLAGS|RUSTDOCFLAGS|RUSTC_WRAPPER|CARGO_(TARGET_DIR|PROFILE_[A-Z0-9_]*|ENCODED_RUSTFLAGS|INCREMENTAL)|CC|CXX|CFLAGS|CXXFLAGS|LDFLAGS|SDKROOT|DEVELOPER_DIR|MACOSX_DEPLOYMENT_TARGET|ANDROID_[A-Z_]*|JAVA_HOME|SKIA_[A-Z_]*)=' | sort
}

# Loads the snapshot once (status 1 and cache off when the worktree is not a usable git checkout).
cache_init() {
  [ "$USE_CACHE" -eq 1 ] || return 0
  if ! TREE_SNAPSHOT="$(worktree_tree)" || [ -z "$TREE_SNAPSHOT" ]; then
    echo "warning: could not snapshot the worktree; stage cache off" >&2
    USE_CACHE=0
    return 0
  fi
  ENV_FINGERPRINT="$(env_fingerprint | git hash-object --stdin)"
  mkdir -p "$CACHE_DIR"
  find "$CACHE_DIR" -type f -mtime +14 -delete 2>/dev/null || true
}

# Fingerprint of stage `$1` in gate mode `$2` (`quick` | `full`). The day bucket of cargo-deny
# follows its advisory database, which changes without any tree change.
stage_key() {
  local extra=""
  [ "$1" != "cargo-deny audit" ] || extra="$(date -u +%Y-%m-%d)"
  printf 'v1\n%s\n%s\n%s\n%s\n%s\n' "$1" "$2" "$TREE_SNAPSHOT" "$ENV_FINGERPRINT" "$extra" | git hash-object --stdin
}

gate_mode() { if [ "$QUICK_MODE" -eq 1 ]; then echo quick; else echo full; fi; }

# Status 0 when stage `$1` already passed for this fingerprint. Quick accepts a full-gate pass;
# the full gate never accepts a quick pass (quick may narrow a stage, e.g. the workspace tests).
stage_cached() {
  [ "$USE_CACHE" -eq 1 ] || return 1
  # Its side effect (the gitignored `*.generated.*` host files) is an input of later stages and
  # is not part of the tree fingerprint; warm, it costs one xtask run.
  [ "$1" != "ABI codegen parity" ] || return 1
  [ -f "$CACHE_DIR/$(stage_key "$1" full)" ] && return 0
  [ "$QUICK_MODE" -eq 1 ] && [ -f "$CACHE_DIR/$(stage_key "$1" quick)" ]
}

# Queues stage `$1` as green; `cache_commit` records the queue.
stage_passed() {
  [ "$USE_CACHE" -eq 1 ] || return 0
  PENDING_GREEN+=("$1")
}

# Slug for per-stage state files (`last-<slug>`: the tree of the stage's last green run).
stage_slug() { printf '%s' "$1" | tr -c 'A-Za-z0-9' '-'; }

# Tree of stage `$1`'s last green run in this cache, if any (and still in the object store).
stage_last_green_tree() {
  local file="$CACHE_DIR/last-$(stage_slug "$1")" tree
  [ "$USE_CACHE" -eq 1 ] && [ -f "$file" ] || return 1
  read -r tree < "$file" || return 1
  git -C "$REPO_ROOT" cat-file -e "$tree^{tree}" 2>/dev/null || return 1
  printf '%s\n' "$tree"
}

# Records every queued pass, unless the worktree changed during the gate (a stage may then have
# run on content other than the snapshot).
cache_commit() {
  [ "$USE_CACHE" -eq 1 ] && [ "${#PENDING_GREEN[@]}" -gt 0 ] || return 0
  local now name mode
  now="$(worktree_tree)" || return 0
  if [ "$now" != "$TREE_SNAPSHOT" ]; then
    echo "note: the worktree changed while the gate ran; no stage result cached" >&2
    return 0
  fi
  mode="$(gate_mode)"
  for name in "${PENDING_GREEN[@]}"; do
    : > "$CACHE_DIR/$(stage_key "$name" "$mode")"
    printf '%s\n' "$TREE_SNAPSHOT" > "$CACHE_DIR/last-$(stage_slug "$name")"
  done
}

# --- Load-aware parallelism ------------------------------------------------------------------------
# On a machine shared with other work, N jobs per CPU only adds context switches: cargo, CMake and
# nextest get the CPUs the 1-minute load average leaves idle (at least 4, at most all of them),
# unless the caller set their knobs.
gate_jobs() {
  local cpus load free
  cpus="$(getconf _NPROCESSORS_ONLN 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4)"
  load="$(uptime | sed -E 's/.*load averages?: *([0-9]+)[.,].*/\1/')"
  case "$load" in ''|*[!0-9]*) load=0 ;; esac
  free=$((cpus - load))
  [ "$free" -ge 4 ] || free=4
  [ "$free" -le "$cpus" ] || free="$cpus"
  echo "$free"
}

apply_gate_jobs() {
  local jobs
  jobs="$(gate_jobs)"
  : "${CARGO_BUILD_JOBS:=$jobs}"
  : "${CMAKE_BUILD_PARALLEL_LEVEL:=$jobs}"
  : "${NEXTEST_TEST_THREADS:=$jobs}"
  export CARGO_BUILD_JOBS CMAKE_BUILD_PARALLEL_LEVEL NEXTEST_TEST_THREADS
}
