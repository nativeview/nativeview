# shellcheck shell=bash
# Suite selection and the background lane for `scripts/check-all.sh` (sourced; it owns
# `REPO_ROOT`, `BUILD_ROOT`, `QUICK_MODE`, `WITH_SUITES`, `DIFF_BASE`, `banner`, `record_result`).
#
# Full mode runs every suite. `--quick` runs the core tier (Rust lints/tests, codegen parity,
# host-cxx/ts, static checks) plus each platform suite whose owned paths the diff against
# `DIFF_BASE` (merge-base with origin/main, plus uncommitted and untracked files) touches, plus
# `--with <id,...>`. Everything quick leaves out still runs in the full gate and in CI.

# Owned path globs of a platform suite id (`case` patterns; `*` also matches `/`). Shared core
# inputs (`packages/core/{abi,codegen,runtime,host-cxx}`) are covered in quick by codegen parity
# and the host-cxx/ts runtimes; their platform consumers run in the full gate / CI. `wasm` owns
# every Rust file of `packages/core`: native Clippy does not see wasm-only `cfg` code.
NATIVE_HOST_INPUTS='packages/modules/*/cxx/* examples/* cxx/*'
suite_paths() {
  case "$1" in
    bench) echo 'benchmarks/* */benches/*' ;;
    scaffold) echo 'packages/tools/scaffold/* packages/tools/arch-invariants/* packages/tools/xtask/* packages/core/codegen/* docs/progress.json docs/architecture.md Cargo.toml' ;;
    host-swift) echo 'packages/core/host-swift/* packages/core/codegen/templates/swift/*' ;;
    host-java) echo 'packages/core/host-java/* packages/core/codegen/templates/java/* packages/core/codegen/templates/kotlin/*' ;;
    host-dart) echo 'packages/core/host-dart/* packages/core/codegen/templates/dart/*' ;;
    skia) echo 'packages/backends/skia* hosts/skia-shell/* packages/modules/*/skia/*' ;;
    rpc) echo 'packages/framework/* packages/backends/web/* examples/fullstack-issues/* packages/core/hash/*' ;;
    wasm) echo 'packages/backends/web* hosts/web-shell/* packages/framework/* packages/modules/*/web/* examples/* packages/core/*.rs packages/core/*/Cargo.toml' ;;
    wasip2) echo 'packages/framework/* examples/fullstack-issues/* packages/core/hash/*' ;;
    web-e2e) echo 'packages/backends/web* hosts/web-shell/* packages/modules/*/web/* packages/core/codegen/templates/ts/* examples/*' ;;
    windows) echo "packages/backends/windows/* hosts/windows-shell/* packages/modules/*/windows/* $NATIVE_HOST_INPUTS" ;;
    qt) echo "packages/backends/qt/* hosts/qt-shell/* packages/modules/*/qt/* $NATIVE_HOST_INPUTS" ;;
    gtk) echo "packages/backends/gtk/* hosts/gtk-shell/* packages/modules/*/gtk/* packages/modules/*/linux/* $NATIVE_HOST_INPUTS" ;;
    native-modules) echo 'packages/modules/*/cxx/* packages/modules/camera/apple/* cxx/*' ;;
    os-modules) echo 'cxx/os-modules/* cxx/cmake/*' ;;
    macos) echo "hosts/macos-shell/* packages/backends/apple/* packages/modules/*/apple/* $NATIVE_HOST_INPUTS" ;;
    ios) echo "hosts/ios-shell/* packages/backends/apple/* packages/modules/*/apple/* $NATIVE_HOST_INPUTS" ;;
    android-jni) echo "hosts/android-shell/* packages/modules/*/android/jni/* $NATIVE_HOST_INPUTS" ;;
    android) echo 'packages/backends/android/* packages/backends/compose/* packages/modules/*/android/* packages/modules/*/compose/* packages/packs/standard-android/* packages/core/host-java/* packages/core/codegen/templates/java/* packages/core/codegen/templates/kotlin/* build-logic/* gradle/*' ;;
    swiftui) echo 'packages/backends/apple/* packages/backends/swiftui/* packages/modules/*/apple/* packages/modules/*/swiftui/* packages/modules/*/Package.swift packages/packs/standard-swift/* packages/core/host-swift/* packages/core/codegen/templates/swift/*' ;;
    flutter) echo 'packages/backends/flutter/* packages/modules/*/dart/* packages/modules/*/flutter/* packages/packs/standard-flutter/* packages/core/host-dart/* packages/core/codegen/templates/dart/* cxx/os-modules/*' ;;
    *) echo "error: unknown suite id '$1'" >&2; return 1 ;;
  esac
}

# Changed files (repo-relative, one per line) vs `DIFF_BASE`, computed once. `--no-renames` lists
# both paths of a move; `core.quotePath=false` keeps non-ASCII paths unquoted. Without a merge-base
# (shallow clone, wrong `--base`) the selection fails closed: every platform suite runs.
CHANGED_FILES_LOADED=0
CHANGED_FILES=""
SELECT_ALL=0
changed_files() {
  if [ "$CHANGED_FILES_LOADED" -eq 0 ]; then
    local base
    base="$(git -C "$REPO_ROOT" merge-base "$DIFF_BASE" HEAD 2>/dev/null || true)"
    if [ -z "$base" ]; then
      echo "warning: no merge-base with $DIFF_BASE; --quick runs every platform suite" >&2
      SELECT_ALL=1
    else
      CHANGED_FILES="$( { git -C "$REPO_ROOT" -c core.quotePath=false diff --no-renames --name-only "$base"; \
        git -C "$REPO_ROOT" -c core.quotePath=false ls-files --others --exclude-standard; } | sort -u)"
    fi
    CHANGED_FILES_LOADED=1
  fi
  printf '%s\n' "$CHANGED_FILES"
}

# Prints the first changed file owned by suite `$1` (status 0), or nothing (status 1).
suite_affected_by() {
  local patterns file pattern found=1 noglob=0
  patterns="$(suite_paths "$1")" || return 1
  case "$-" in *f*) noglob=1 ;; esac
  set -f  # the globs must reach `case` unexpanded
  while IFS= read -r file; do
    [ -n "$file" ] || continue
    for pattern in $patterns; do
      # shellcheck disable=SC2254 # `pattern` is a glob on purpose.
      case "$file" in $pattern) printf '%s\n' "$file"; found=0; break 2 ;; esac
    done
  done <<EOF
$(changed_files)
EOF
  [ "$noglob" -eq 1 ] || set +f
  return "$found"
}

# Exits 2 unless every id of the comma-separated `--with` list is a known suite (or `all`).
validate_with_suites() {
  local id rest="$1,"
  while [ -n "$rest" ]; do
    id="${rest%%,*}"
    rest="${rest#*,}"
    [ -z "$id" ] || [ "$id" = all ] || suite_paths "$id" >/dev/null || exit 2
  done
}

# Status 0 when the platform suite `$1` is left out of this run: records it as SKIP under the name
# `$2`. Callers write `if quick_skip <id> "<Name>"; then :; elif <toolchain checks>; then run…`.
quick_skip() {
  local id="$1" name="$2" hit
  suite_paths "$id" >/dev/null || exit 2  # a typo must not skip a suite silently
  [ "$QUICK_MODE" -eq 1 ] || return 1
  case ",$WITH_SUITES," in *",$id,"*|*",all,"*) return 1 ;; esac
  [ "$SELECT_ALL" -eq 0 ] || return 1
  hit="$(suite_affected_by "$id")"
  if [ -n "$hit" ]; then
    printf '[quick] %s selected: diff touches %s\n' "$name" "$hit"
    return 1
  fi
  record_result "$name" "SKIP" "-" "full gate only (--quick; no owned path changed; --with $id)"
  return 0
}

# --- Background lane -----------------------------------------------------------------------------
# Light suites that never build with cargo (static scans, Python, Node) run concurrently with the
# cargo lane; cargo stages stay sequential in the foreground (one build at a time bounds memory and
# they would serialize on the target-dir lock anyway). Output goes to a per-suite log, printed on join.

# Kills process `$1` and its descendants, children first (cargo -> rustc, cmake -> ninja -> cc):
# killing only the suite's shell leaves its build running and writing into the next run's log.
kill_tree() {
  local child
  command -v pgrep >/dev/null 2>&1 || { kill "$1" 2>/dev/null || true; return 0; }
  for child in $(pgrep -P "$1" 2>/dev/null); do
    kill_tree "$child"
  done
  kill "$1" 2>/dev/null || true
}

# The foreground suite's pid while it runs (scripts/check-all.sh `run_suite`).
SUITE_PID=""

# INT / TERM: stop the running suite and the background lane with all their descendants; the EXIT
# trap then removes the lock and scratch files.
on_gate_signal() {
  local pid
  [ -z "$SUITE_PID" ] || kill_tree "$SUITE_PID"
  for pid in ${BG_PIDS[@]+"${BG_PIDS[@]}"}; do
    kill_tree "$pid"
  done
  exit 130
}

BG_NAMES=()
BG_PIDS=()
BG_NOTES=()
BG_LOGS=()

run_suite_bg() {
  local name="$1" fn="$2" note="${3:-}"
  if stage_cached "$name"; then
    record_result "$name" "PASS" "cached" "$note"
    return 0
  fi
  local slot="${#BG_NAMES[@]}"
  local log="$BUILD_ROOT/bg-$slot.log"
  (
    start_s="$SECONDS"
    set +e  # not `( … ) || rc=$?`: bash ignores errexit inside a `||` operand
    ( set -euo pipefail; "$fn" ) > "$log" 2>&1
    printf '%s %s\n' "$?" "$((SECONDS - start_s))" > "$log.status"
  ) &
  BG_NAMES+=("$name")
  BG_PIDS+=("$!")
  BG_NOTES+=("$note")
  BG_LOGS+=("$log")
  printf '[bg] started %s\n' "$name"
}

join_bg_suites() {
  local i=0 rc elapsed
  while [ "$i" -lt "${#BG_NAMES[@]}" ]; do
    wait "${BG_PIDS[$i]}" || true
    banner "${BG_NAMES[$i]} (background)"
    rc=1
    elapsed="?"
    if [ -f "${BG_LOGS[$i]}.status" ]; then
      read -r rc elapsed < "${BG_LOGS[$i]}.status"
    fi
    if [ "$rc" -eq 0 ]; then
      tail -n 5 "${BG_LOGS[$i]}"
      record_result "${BG_NAMES[$i]}" "PASS" "${elapsed}s" "${BG_NOTES[$i]}"
      stage_passed "${BG_NAMES[$i]}"
    else
      cat "${BG_LOGS[$i]}"
      record_result "${BG_NAMES[$i]}" "FAIL" "${elapsed}s" "exit code $rc"
    fi
    i=$((i + 1))
  done
}
