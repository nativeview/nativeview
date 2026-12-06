# shellcheck shell=bash
# Stage result cache and load-aware job limits for `scripts/check-all.sh` (sourced after
# `scripts/check-select.sh`; it owns `REPO_ROOT`, `BUILD_ROOT`, `CARGO_TARGET_ROOT`, `QUICK_MODE`).
#
# A stage that passed is recorded under its fingerprint: the git tree of the whole worktree
# (tracked + untracked, non-ignored, uncommitted content included), the environment (toolchains,
# SDKs, cargo / CMake / compiler variables, cargo config, gitignored dependency resolutions), the
# gate mode and the stage name. A later run with the same fingerprint reports it as
# `PASS cached` without running it; any changed byte re-runs it. Passes are recorded at the end
# of the gate, and only when no fingerprinted file was written while the gate ran (a change that
# was reverted meanwhile still counts). `--no-cache` runs every stage.

USE_CACHE=1
CACHE_DIR="$CARGO_TARGET_ROOT/nv-check-cache"
# Snapshot trees go to an object directory of their own (the repository's objects as alternates),
# so gate runs never grow `.git/objects`; it is dropped when it outgrows `SNAPSHOT_OBJECTS_MAX_KB`.
SNAPSHOT_OBJECTS="$CACHE_DIR/objects"
SNAPSHOT_OBJECTS_MAX_KB=$((512 * 1024))
GATE_STAMP="$CACHE_DIR/gate-start.$$"
TREE_SNAPSHOT=""
ENV_FINGERPRINT=""
PENDING_GREEN=()

# git with the snapshot object directory (reads fall through to the repository's objects).
snapshot_git() {
  local common
  common="$(git -C "$REPO_ROOT" rev-parse --path-format=absolute --git-common-dir)" || return 1
  mkdir -p "$SNAPSHOT_OBJECTS"
  GIT_OBJECT_DIRECTORY="$SNAPSHOT_OBJECTS" GIT_ALTERNATE_OBJECT_DIRECTORIES="$common/objects" \
    git -C "$REPO_ROOT" "$@"
}

# The worktree as a git tree object: a scratch copy of the index plus `add -A`, which re-hashes
# only stat-dirty files.
worktree_tree() {
  local index rc
  index="$BUILD_ROOT/snapshot.index.$$"
  cp "$(git -C "$REPO_ROOT" rev-parse --path-format=absolute --git-path index)" "$index" 2>/dev/null || rm -f "$index"
  GIT_INDEX_FILE="$index" snapshot_git add -A >/dev/null 2>&1 &&
    GIT_INDEX_FILE="$index" snapshot_git write-tree
  rc=$?
  rm -f "$index"
  return "$rc"
}

# Real path + size + mtime of a binary (Homebrew / SDK upgrades replace the file or its versioned
# path), or nothing when it is not installed.
file_stamp() {
  local path
  path="$(realpath "$1" 2>/dev/null || echo "$1")"
  [ -e "$path" ] || return 0
  printf '%s %s\n' "$path" "$(ls -lLn "$path" 2>/dev/null | awk '{print $5, $6, $7, $8}')"
}

# Gitignored files that pin what a suite resolves (npm / pub / SwiftPM / CocoaPods / Gradle locks,
# installed `node_modules`, pub's package config), by content.
ignored_resolution_inputs() {
  local entry
  git -C "$REPO_ROOT" ls-files -z -o -i --exclude-standard --directory 2>/dev/null |
    while IFS= read -r -d '' entry; do
      case "$entry" in
        target/*|*/target/*) ;;
        *node_modules/) [ ! -f "$REPO_ROOT/${entry}.package-lock.json" ] || printf '%s\n' "${entry}.package-lock.json" ;;
        *.dart_tool/) [ ! -f "$REPO_ROOT/${entry}package_config.json" ] || printf '%s\n' "${entry}package_config.json" ;;
        *pubspec.lock|*package-lock.json|*yarn.lock|*pnpm-lock.yaml|*bun.lock|*bun.lockb|*Package.resolved|*Podfile.lock|*gradle.lockfile)
          printf '%s\n' "$entry" ;;
      esac
    done |
    while IFS= read -r entry; do
      printf '%s %s\n' "$entry" "$(git hash-object "$REPO_ROOT/$entry" 2>/dev/null)"
    done
}

# Everything outside the tree a stage's result depends on.
env_fingerprint() {
  local tool path config
  for tool in cc c++ clang gcc g++ cmake ninja make ccache node npm npx ast-grep cargo-deny cargo-nextest \
    python3 swift xcodebuild javac java dart flutter gradle wasm-bindgen wasm-pack wasm-opt wasmtime \
    google-chrome chromium chromium-browser qmake6 pkg-config; do
    path="$(command -v "$tool" 2>/dev/null)" || continue
    printf '%s ' "$tool"
    file_stamp "$path"
  done
  [ -z "${NV_CHROME_BIN:-}" ] || file_stamp "$NV_CHROME_BIN"
  file_stamp "/Applications/Google Chrome.app/Contents/Info.plist"
  rustc -vV 2>/dev/null
  rustup target list --installed 2>/dev/null
  for config in "${CARGO_HOME:-$HOME/.cargo}/config" "${CARGO_HOME:-$HOME/.cargo}/config.toml"; do
    [ ! -f "$config" ] || printf '%s %s\n' "$config" "$(git hash-object "$config")"
  done
  if command -v xcrun >/dev/null 2>&1; then
    # Command Line Tools updates change the SDK without touching Xcode; its SDKSettings.json
    # carries the version (`xcrun --show-sdk-version` costs seconds uncached).
    xcode-select -p 2>/dev/null
    file_stamp "$(xcode-select -p 2>/dev/null)/../Info.plist"
    file_stamp "$(xcrun --show-sdk-path 2>/dev/null)/SDKSettings.json"
  fi
  uname -sm
  # Build-relevant variables, minus the knobs the gate itself sets (scheduling only).
  env | grep -E '^(CI|NV_[A-Z0-9_]*|RUST[A-Z0-9_]*|CARGO_[A-Z0-9_]*|CMAKE_[A-Z0-9_]*|CC|CXX|AR|LD|[A-Z]*FLAGS|SDKROOT|DEVELOPER_DIR|[A-Z]*_DEPLOYMENT_TARGET|ANDROID_[A-Z0-9_]*|NDK_[A-Z0-9_]*|JAVA_HOME|GRADLE_[A-Z0-9_]*|FLUTTER_[A-Z0-9_]*|PUB_[A-Z0-9_]*|SKIA_[A-Z0-9_]*|WASM[A-Z0-9_]*|PKG_CONFIG[A-Z0-9_]*|QT[A-Z0-9_]*)=' |
    grep -vE '^(CARGO_BUILD_JOBS|CMAKE_BUILD_PARALLEL_LEVEL|CARGO_TERM_[A-Z_]*|CARGO_LOG)=' | sort
  ignored_resolution_inputs
}

# Loads the snapshot once (cache off when the worktree is not a usable git checkout).
cache_init() {
  [ "$USE_CACHE" -eq 1 ] || return 0
  mkdir -p "$CACHE_DIR"
  find "$CACHE_DIR" -maxdepth 1 -type f -mtime +14 -delete 2>/dev/null || true
  if [ -d "$SNAPSHOT_OBJECTS" ] && [ "$(du -sk "$SNAPSHOT_OBJECTS" | awk '{print $1}')" -gt "$SNAPSHOT_OBJECTS_MAX_KB" ]; then
    rm -rf "$SNAPSHOT_OBJECTS" "$CACHE_DIR"/last-*  # last-green trees lived there
  fi
  : > "$GATE_STAMP"  # before the snapshot: a write after it is newer than the stamp
  if ! TREE_SNAPSHOT="$(worktree_tree)" || [ -z "$TREE_SNAPSHOT" ]; then
    echo "warning: could not snapshot the worktree; stage cache off" >&2
    USE_CACHE=0
    return 0
  fi
  ENV_FINGERPRINT="$(env_fingerprint | git hash-object --stdin)"
}

# Fingerprint of stage `$1` in gate mode `$2` (`quick` | `full`). The day bucket of cargo-deny
# follows its advisory database, which changes without any tree change.
stage_key() {
  local extra=""
  [ "$1" != "cargo-deny audit" ] || extra="$(date -u +%Y-%m-%d)"
  printf 'v2\n%s\n%s\n%s\n%s\n%s\n' "$1" "$2" "$TREE_SNAPSHOT" "$ENV_FINGERPRINT" "$extra" | git hash-object --stdin
}

gate_mode() { if [ "$QUICK_MODE" -eq 1 ]; then echo quick; else echo full; fi; }

# Stages whose inputs the fingerprint cannot see: codegen's side effect (the gitignored
# `*.generated.*` host files later stages read; warm, it costs one xtask run) and the web E2E run
# against a prebuilt gitignored `hosts/web-shell/pkg/`.
stage_uncacheable() {
  case "$1" in
    "ABI codegen parity"|"Web WASM E2E (CDP, existing pkg/)") return 0 ;;
    *) return 1 ;;
  esac
}

# Status 0 when stage `$1` already passed for this fingerprint. Quick accepts a full-gate pass;
# the full gate never accepts a quick pass (quick may narrow a stage, e.g. the workspace tests).
stage_cached() {
  [ "$USE_CACHE" -eq 1 ] || return 1
  ! stage_uncacheable "$1" || return 1
  [ -f "$CACHE_DIR/$(stage_key "$1" full)" ] && return 0
  [ "$QUICK_MODE" -eq 1 ] && [ -f "$CACHE_DIR/$(stage_key "$1" quick)" ]
}

# Queues stage `$1` as green; `cache_commit` records the queue.
stage_passed() {
  [ "$USE_CACHE" -eq 1 ] || return 0
  PENDING_GREEN+=("$1")
}

# Per-stage state file: the tree of the stage's last green run under this environment (after a
# toolchain or env change nothing counts as green, so quick selection starts from the merge-base).
stage_last_green_file() {
  printf '%s/last-%s-%s' "$CACHE_DIR" "$(printf '%s' "$1" | tr -c 'A-Za-z0-9' '-')" "${ENV_FINGERPRINT:0:16}"
}

# Tree of stage `$1`'s last green run, if any (and still in the snapshot object store).
stage_last_green_tree() {
  local file tree
  file="$(stage_last_green_file "$1")"
  [ "$USE_CACHE" -eq 1 ] && [ -f "$file" ] || return 1
  read -r tree < "$file" || return 1
  snapshot_git cat-file -e "$tree^{tree}" 2>/dev/null || return 1
  printf '%s\n' "$tree"
}

# Prints the first fingerprinted file (tracked or untracked, non-ignored) written after the gate
# started, if any.
written_during_gate() {
  (cd "$REPO_ROOT" && git ls-files -z -co --exclude-standard |
    xargs -0 sh -c 'find "$@" -maxdepth 0 -newer "$0" -print 2>/dev/null' "$GATE_STAMP" | head -n 1)
}

# Records every queued pass, unless a fingerprinted file changed during the gate (a stage may
# then have run on other content, even when the change was reverted since).
cache_commit() {
  [ "$USE_CACHE" -eq 1 ] || return 0
  local now name mode written
  if [ "${#PENDING_GREEN[@]}" -gt 0 ]; then
    now="$(worktree_tree)" || now=""
    written="$(written_during_gate || true)"
    if [ "$now" != "$TREE_SNAPSHOT" ] || [ -n "$written" ]; then
      echo "note: the worktree changed while the gate ran (${written:-files added or removed}); no stage result cached" >&2
    else
      mode="$(gate_mode)"
      for name in "${PENDING_GREEN[@]}"; do
        : > "$CACHE_DIR/$(stage_key "$name" "$mode")"
        printf '%s\n' "$TREE_SNAPSHOT" > "$(stage_last_green_file "$name")"
      done
    fi
  fi
  rm -f "$GATE_STAMP"
}

# --- Load-aware parallelism ------------------------------------------------------------------------
# On a machine shared with other work, N jobs per CPU only adds context switches: cargo, CMake and
# nextest get the CPUs the 1-minute load average leaves idle, unless the caller set their knobs.
# The floor is half the CPUs: under a load far above the CPU count, the scheduler shares time per
# runnable thread, so fewer jobs only slow the gate without relieving the other work much.
gate_jobs() {
  local cpus load free floor
  cpus="$(getconf _NPROCESSORS_ONLN 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4)"
  load="$(uptime | sed -E 's/.*load averages?: *([0-9]+)[.,].*/\1/')"
  case "$load" in ''|*[!0-9]*) load=0 ;; esac
  free=$((cpus - load))
  floor=$((cpus / 2))
  [ "$floor" -ge 2 ] || floor=2
  [ "$free" -ge "$floor" ] || free="$floor"
  [ "$free" -le "$cpus" ] || free="$cpus"
  echo "$free"
}

apply_gate_jobs() {
  local jobs
  jobs="$(gate_jobs)"
  : "${CARGO_BUILD_JOBS:=$jobs}"
  : "${CMAKE_BUILD_PARALLEL_LEVEL:=$jobs}"
  : "${NEXTEST_TEST_THREADS:=$jobs}"
  # ccache hashes absolute paths and the cwd by default, so every worktree misses every other
  # worktree's objects; relative to the checkout they hit (same source text, same flags).
  : "${CCACHE_BASEDIR:=$REPO_ROOT}"
  : "${CCACHE_NOHASHDIR:=true}"
  export CARGO_BUILD_JOBS CMAKE_BUILD_PARALLEL_LEVEL NEXTEST_TEST_THREADS CCACHE_BASEDIR CCACHE_NOHASHDIR
}
