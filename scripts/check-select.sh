# shellcheck shell=bash
# Suite selection (`--only`), load-aware job limits and the background lane for
# `scripts/check-all.sh` (sourced; it owns `REPO_ROOT`, `BUILD_ROOT`, `ONLY_SUITES`, `banner`,
# `record_result`).

# Every suite id `--only` accepts; `docs/iteration-speed.md` says which paths each suite covers.
SUITE_IDS="abi ast-grep cargo-deny hakari arch arch-debt scaffold host-ts host-cxx host-swift host-java host-dart host-kits clippy workspace workspace-e2e module-examples bench skia tui features codegen-js wasm wasip2 web-e2e docs-site windows qt gtk native-modules os-modules macos ios android-jni android swiftui flutter"

# Exits 2 unless every id of the comma-separated list `$1` is in `SUITE_IDS`.
validate_suite_ids() {
  local id rest="$1,"
  while [ -n "$rest" ]; do
    id="${rest%%,*}"
    rest="${rest#*,}"
    [ -n "$id" ] || continue
    case " $SUITE_IDS " in
      *" $id "*) ;;
      *) echo "error: unknown suite id '$id' (known: $SUITE_IDS)" >&2; exit 2 ;;
    esac
  done
}

# Status 0 when `--only` leaves suite `$1` out (it is not run and not reported).
unselected() {
  case " $SUITE_IDS " in
    *" $1 "*) ;;
    *) echo "error: unknown suite id '$1'" >&2; exit 2 ;;  # a typo must not drop a suite silently
  esac
  [ -n "$ONLY_SUITES" ] || return 1
  case ",$ONLY_SUITES," in *",$1,"*) return 1 ;; esac
  return 0
}

# --- Load-aware parallelism ------------------------------------------------------------------------
# On a machine shared with other work, N jobs per CPU only adds context switches: cargo, CMake and
# nextest get the CPUs the 1-minute load average leaves idle, unless the caller set their knobs.
# The floor is half the CPUs: under a load far above the CPU count, the scheduler shares time per
# runnable thread, so fewer jobs only slow the run without relieving the other work much.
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

# --- Suite bodies ----------------------------------------------------------------------------------
# Runs suite function `$1` in a subshell. Its status is non-zero when a step failed under errexit or
# an `attempt` did.
suite_body() (
  set -euo pipefail
  SUITE_RC=0
  "$1"
  exit "$SUITE_RC"
)

# Runs one step that later steps do not need: a failure fails the suite, but the suite goes on, so one
# run reports every independent failure. Not for use inside a nested subshell (it would lose
# `SUITE_RC`).
attempt() {
  "$@" && return 0
  printf 'error: step failed: %s\n' "$*" >&2
  SUITE_RC=1
}

# --- Background lane -----------------------------------------------------------------------------
# Light suites that never build with cargo (static scans, Node) run concurrently with the cargo
# lane; cargo stages stay sequential in the foreground (one build at a time bounds memory and they
# would serialize on the target-dir lock anyway). Output goes to a per-suite log, printed on join.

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
  local slot="${#BG_NAMES[@]}"
  local log="$BUILD_ROOT/bg-$slot.log"
  (
    start_s="$SECONDS"
    set +e  # not `suite_body … || rc=$?`: bash ignores errexit inside a `||` operand
    suite_body "$fn" > "$log" 2>&1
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
    else
      cat "${BG_LOGS[$i]}"
      record_result "${BG_NAMES[$i]}" "FAIL" "${elapsed}s" "exit code $rc"
    fi
    i=$((i + 1))
  done
}
