#!/usr/bin/env bash
# Landing gate for `main`: checks the exact commit being pushed, never the (possibly dirty) working
# tree, in one persistent snapshot worktree with its own warm `target/` (`<git-common-dir>/nve-land-check`,
# serialized by a lock), then runs:
#   1. `cargo check --locked --workspace --all-targets` (every crate, example and test target);
#   2. the placement guards: growth (arch-invariants `placement::growth`) over <base>..<commit>
#      (every placement table growth needs a `Placement-Growth: <TABLE> <key>: <reason>` commit
#      trailer) and the backend / host production LOC ratchets on the pushed tree;
#   3. the build-only (compile + link, no tests) consumer suites of every changed shared host path (`consumers-of`), skipping
#      (and naming) those this machine cannot build.
#
# Usage:
#   scripts/land-check.sh run [<commit> [<base>]]   check <commit> (default HEAD); changed paths are
#                                                   <base>..<commit> (default: merge-base with origin/main)
#   scripts/land-check.sh plan [<commit> [<base>]]  print the changed paths' suites without building
#   scripts/land-check.sh consumers-of <path>...    print the consumer suites of repo-relative paths
#   scripts/land-check.sh hook <remote> <url>       `pre-push` mode: reads git's ref lines on stdin and
#                                                   checks a push to refs/heads/main
#   scripts/land-check.sh install                   git config core.hooksPath scripts/hooks

# Hooks run with GIT_DIR & co. set; left in place they would point `git -C <snapshot>` at the pusher's
# worktree (a `checkout -f` there would discard its edits).
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_PREFIX GIT_COMMON_DIR

LAND_ZERO_SHA="0000000000000000000000000000000000000000"

# Every consumer suite, in run order (cheapest and most widely shared first).
LAND_SUITES="host-cxx native-modules macos-shell ios-sim windows-shell windows-mingw qt-shell gtk-shell android-shell host-swift swiftui-kit"
LAND_CXX_SUITES="host-cxx native-modules macos-shell ios-sim windows-shell windows-mingw qt-shell gtk-shell android-shell"
LAND_SWIFT_SUITES="host-swift swiftui-kit"

# Consumer suites of one repo-relative path (space-separated; empty when it has none).
land_consumers_of_path() {
  case "$1" in
    # The ABI crates, codegen and Direct-FFI specs generate the headers / sources every host compiles.
    packages/core/abi/* | packages/core/abi-macros/* | packages/core/codegen/* | packages/modules/*/spec/*)
      echo "$LAND_CXX_SUITES $LAND_SWIFT_SUITES" ;;
    packages/core/host-cxx/* | cxx/* | packages/modules/*/cxx/* | packages/modules/*/apple/*)
      echo "$LAND_CXX_SUITES" ;;
    packages/core/host-swift/*) echo "$LAND_SWIFT_SUITES" ;;
    hosts/apple-common/*) echo "macos-shell ios-sim" ;;
    hosts/macos-shell/*) echo "macos-shell" ;;
    hosts/ios-shell/*) echo "ios-sim" ;;
    hosts/windows-shell/*) echo "windows-shell windows-mingw" ;;
    hosts/qt-shell/*) echo "qt-shell" ;;
    hosts/gtk-shell/*) echo "gtk-shell" ;;
    hosts/android-shell/*) echo "android-shell" ;;
    hosts/swiftui-kit/*) echo "swiftui-kit" ;;
  esac
}

# Consumer suites of all given paths, deduplicated, one per line in `LAND_SUITES` order.
land_consumers_of() {
  local hit=" " path suite
  for path in "$@"; do
    for suite in $(land_consumers_of_path "$path"); do hit="$hit$suite "; done
  done
  for suite in $LAND_SUITES; do
    case "$hit" in *" $suite "*) echo "$suite" ;; esac
  done
}

# Prints why `$1` cannot be built on this machine (status 0), or nothing (status 1).
land_suite_missing() {
  local tool
  case "$1" in
    host-cxx)
      tool="$(host_runtime_missing_tool cxx)" && { printf '%s not found' "$tool"; return 0; } ;;
    native-modules | windows-shell)
      has_cmake || { printf 'cmake not found'; return 0; } ;;
    macos-shell)
      [ "$OS_NAME" = "Darwin" ] || { printf 'requires macOS'; return 0; }
      has_cmake || { printf 'cmake not found'; return 0; } ;;
    ios-sim)
      [ "$OS_NAME" = "Darwin" ] || { printf 'requires macOS'; return 0; }
      xcrun --sdk iphonesimulator --show-sdk-path >/dev/null 2>&1 \
        || { printf 'iphonesimulator SDK not installed'; return 0; } ;;
    windows-mingw)
      case "$OS_NAME" in MINGW* | MSYS* | CYGWIN*) printf 'native Windows: windows-shell builds it'; return 0 ;; esac
      has_cmake && command -v ninja >/dev/null 2>&1 && has_mingw_cross \
        || { printf 'needs cmake, ninja, x86_64-w64-mingw32-g++ and the x86_64-pc-windows-gnu target'; return 0; } ;;
    qt-shell)
      has_cmake && has_qt6 || { printf 'cmake or Qt 6 not found'; return 0; } ;;
    gtk-shell)
      has_cmake && command -v pkg-config >/dev/null 2>&1 && pkg-config --exists gtk4 \
        || { printf 'cmake or gtk4 (pkg-config) not found'; return 0; } ;;
    android-shell)
      has_cmake && detect_java_home >/dev/null || { printf 'cmake or JDK JNI headers not found'; return 0; } ;;
    host-swift | swiftui-kit)
      command -v swift >/dev/null 2>&1 || { printf 'swift not found'; return 0; } ;;
    *)
      printf 'unknown suite %s' "$1"; return 0 ;;
  esac
  return 1
}

# Builds (compile + link; `check-all.sh` runs the tests) consumer suite `$1` of `$REPO_ROOT`.
land_run_suite() {
  case "$1" in
    host-cxx) cmake_build_host packages/core/host-cxx host-cxx -DCMAKE_BUILD_TYPE=Debug -DNVE_HOST_CXX_WITH_RUNTIME=ON ;;
    native-modules) build_native_modules ;;
    macos-shell) cmake_build_host hosts/macos-shell macos-shell ;;
    ios-sim) suite_ios_simulator_sdk ;;
    windows-shell | qt-shell | gtk-shell) cmake_build_host "hosts/$1" "$1" ;;
    windows-mingw) suite_windows_mingw_cross ;;
    android-shell) JAVA_HOME="$(detect_java_home)" cmake_build_host hosts/android-shell android-shell ;;
    host-swift) land_swift_build packages/core/host-swift host-swift ;;
    swiftui-kit) land_swift_build hosts/swiftui-kit swiftui-kit ;;
    *) echo "error: unknown suite '$1'" >&2; return 2 ;;
  esac
}

land_swift_build() {
  swift build --build-tests --package-path "$REPO_ROOT/$1" --scratch-path "$BUILD_ROOT/$2" \
    -Xswiftc -warnings-as-errors
}

# Loads the toolchain helpers and suite definitions of the tree at `$REPO_ROOT`.
land_source_suites() {
  OS_NAME="$(uname -s)"
  CMAKE_GEN_ARGS=()
  command -v ninja >/dev/null 2>&1 && CMAKE_GEN_ARGS=(-G Ninja)
  # shellcheck source=scripts/check-suites.sh
  source "$REPO_ROOT/scripts/check-suites.sh"
  # shellcheck source=scripts/host-runtimes.sh
  source "$REPO_ROOT/scripts/host-runtimes.sh"
}

land_default_base() {
  git rev-parse -q --verify refs/remotes/origin/main >/dev/null && git merge-base "$1" refs/remotes/origin/main
}

# Base of a push to main: the remote's old tip when we have it, else the merge-base with the
# remote-tracking main; empty (= every suite) when neither exists.
land_push_base() {
  local commit="$1" remote="$2" remote_sha="$3"
  if [ "$remote_sha" != "$LAND_ZERO_SHA" ] && git cat-file -e "$remote_sha^{commit}" 2>/dev/null; then
    printf '%s\n' "$remote_sha"
  elif git rev-parse -q --verify "refs/remotes/$remote/main" >/dev/null; then
    git merge-base "$commit" "refs/remotes/$remote/main"
  fi
}

# Prints the changed paths of `$1..$2`; every consumer suite runs when the base is empty.
land_changed_paths() {
  [ -n "$1" ] && git diff --name-only --no-renames "$1" "$2"
}

# Sets LAND_RUN (suites to build) and LAND_SKIP (`suite: reason` lines) for `<base> <commit>`.
land_plan() {
  local base="$1" commit="$2" suite reason suites path
  local paths=()
  if [ -z "$base" ]; then
    suites="$LAND_SUITES"
  else
    while IFS= read -r path; do paths+=("$path"); done < <(land_changed_paths "$base" "$commit")
    suites="$(land_consumers_of ${paths[@]+"${paths[@]}"})"
  fi
  LAND_RUN=""
  LAND_SKIP=""
  for suite in $suites; do
    if reason="$(land_suite_missing "$suite")"; then
      LAND_SKIP="$LAND_SKIP$suite: $reason"$'\n'
    else
      LAND_RUN="$LAND_RUN $suite"
    fi
  done
}

land_print_plan() {
  printf 'land-check: commit %s, base %s\n' "$(git rev-parse --short "$2")" "${1:+$(git rev-parse --short "$1")}"
  [ -n "$1" ] || printf '  no base: every consumer suite\n'
  printf '  cargo check --locked --workspace --all-targets\n'
  printf '  placement growth %s..%s + LOC ratchets\n' "$(land_growth_base "$1" "$2" | cut -c1-9)" "$(git rev-parse --short "$2")"
  printf '  consumer suites:%s\n' "${LAND_RUN:- none}"
  if [ -n "$LAND_SKIP" ]; then
    printf '  skipped (not buildable here):\n'
    printf '%s' "$LAND_SKIP" | sed 's/^/    /'
  fi
}

# Base of the placement growth range: the landing base, else the commit's parent (a new `main`).
land_growth_base() {
  if [ -n "$1" ]; then printf '%s\n' "$1"; else git rev-parse -q --verify "$2~1^{commit}"; fi
}

# The placement growth guard over `<base>..<commit>` plus the backend / host production LOC
# ratchets, in the current (snapshot) tree: one test binary, one run.
land_placement() {
  local base ratchets="backend_prod_loc_within_ratchet host_prod_loc_within_ratchet"
  base="$(land_growth_base "$LAND_BASE" "$LAND_COMMIT")" || {
    echo "root commit: no placement growth base"
    # shellcheck disable=SC2086
    cargo test --locked -q -p nve-arch-invariants --test placement -- --exact $ratchets
    return
  }
  # shellcheck disable=SC2086
  NVE_PLACEMENT_BASE="$base" NVE_PLACEMENT_HEAD="$LAND_COMMIT" \
    cargo test --locked -q -p nve-arch-invariants --test placement -- --exact growth::placement_tables_only_shrink $ratchets
}

# Holds `$1` (a directory lock) for this process; steals it from a dead holder.
land_lock() {
  local lock="$1" owner said=0
  while ! mkdir "$lock" 2>/dev/null; do
    owner="$(cat "$lock/pid" 2>/dev/null || true)"
    if { [ -n "$owner" ] && ! kill -0 "$owner" 2>/dev/null; } \
      || { [ -z "$owner" ] && [ -n "$(find "$lock" -maxdepth 0 -mmin +1 2>/dev/null)" ]; }; then
      echo "land-check: removing the stale lock of ${owner:-an unknown process}" >&2
      rm -rf "$lock"
      continue
    fi
    [ "$said" -eq 1 ] || echo "land-check: waiting for the land check of pid ${owner:-?} ($lock)" >&2
    said=1
    sleep 2
  done
  echo "$$" >"$lock/pid"
}

# Checks out `$2` detached in the snapshot worktree `$1`, (re)creating it when missing or broken.
land_snapshot() {
  local snap="$1" commit="$2"
  if [ -e "$snap" ] && ! git -C "$snap" rev-parse --git-dir >/dev/null 2>&1; then
    echo "land-check: recreating the broken snapshot worktree $snap" >&2
    rm -rf "$snap"
  fi
  if [ -e "$snap" ]; then
    git -C "$snap" checkout -q --detach -f "$commit"
  else
    git worktree prune
    git worktree add -q --detach "$snap" "$commit"
  fi
}

# Resolves `[<commit> [<base>]]` into LAND_COMMIT / LAND_BASE, plans and prints the plan.
land_prepare() {
  LAND_COMMIT="$(git rev-parse --verify "${1:-HEAD}^{commit}")" || return 2
  if [ "$#" -ge 2 ]; then
    LAND_BASE="$2"
    [ -z "$LAND_BASE" ] || LAND_BASE="$(git rev-parse --verify "$LAND_BASE^{commit}")" || return 2
  else
    LAND_BASE="$(land_default_base "$LAND_COMMIT")"
  fi
  REPO_ROOT="$(git rev-parse --show-toplevel)"
  land_source_suites
  land_plan "$LAND_BASE" "$LAND_COMMIT"
  land_print_plan "$LAND_BASE" "$LAND_COMMIT"
}

land_run() {
  local common snap lock status=0 suite failed=""
  land_prepare "$@" || return 2

  common="$(cd "$(git rev-parse --git-common-dir)" && pwd)"
  snap="$common/nve-land-check"
  lock="$common/nve-land-check.lock"
  land_lock "$lock"
  # shellcheck disable=SC2064
  trap "rm -rf '$lock'" EXIT
  land_snapshot "$snap" "$LAND_COMMIT" || return 1

  # Everything below builds the pushed tree, with its own suite definitions and warm caches.
  REPO_ROOT="$snap"
  BUILD_ROOT="$snap/target/land-check"
  export CARGO_TARGET_DIR="$snap/target"
  # No compiler cache wrapper: kache replays build-script runs and crates across checkouts
  # (docs/UPSTREAM.md), and a first gate run had build scripts SIGKILLed under it. The gate must
  # prove the pushed tree builds; the snapshot's own persistent target dir keeps it warm.
  export RUSTC_WRAPPER="" CARGO_BUILD_RUSTC_WRAPPER=""
  mkdir -p "$BUILD_ROOT"
  land_source_suites
  cd "$REPO_ROOT" || return 1

  printf '\n== cargo check --workspace --all-targets ==\n'
  cargo check --locked --workspace --all-targets || { status=1; failed="$failed cargo-check"; }
  printf '\n== placement growth + LOC ratchets ==\n'
  land_placement || { status=1; failed="$failed placement"; }
  if [ -n "$LAND_RUN" ]; then
    printf '\n== codegen abi ==\n'
    cargo run --locked -q -p nve-cli -- codegen abi >/dev/null || { status=1; failed="$failed codegen"; }
  fi
  for suite in $LAND_RUN; do
    printf '\n== %s ==\n' "$suite"
    (set -euo pipefail; land_run_suite "$suite") || { status=1; failed="$failed $suite"; }
  done

  if [ "$status" -eq 0 ]; then
    printf '\nland-check: PASS%s\n' "${LAND_SKIP:+ (some suites skipped, see above)}"
  else
    printf '\nland-check: FAIL:%s\n' "$failed" >&2
  fi
  return "$status"
}

# `pre-push`: stdin lines are `<local ref> <local sha> <remote ref> <remote sha>`.
land_hook() {
  local remote="$1" local_sha remote_ref remote_sha
  while read -r _ local_sha remote_ref remote_sha; do
    [ "$remote_ref" = "refs/heads/main" ] || continue
    [ "$local_sha" != "$LAND_ZERO_SHA" ] || continue  # deleting main: nothing to build
    [ "$local_sha" != "$remote_sha" ] || continue
    land_run "$local_sha" "$(land_push_base "$local_sha" "$remote" "$remote_sha")" </dev/null || {
      echo "land-check: push to main refused; fix the failures above (git push --no-verify bypasses it)" >&2
      return 1
    }
  done
  return 0
}

# Bash reads a script as it runs it: a long gate run outlives edits to this file (a commit,
# rebase or checkout in the pushing worktree), so the dispatch below must `exit` inside the one
# compound command bash has already parsed, never read on past `fi` into the rewritten file.
if [ "${BASH_SOURCE[0]}" = "$0" ]; then
  set -uo pipefail
  cmd="${1:-}"
  [ "$#" -gt 0 ] && shift
  case "$cmd" in
    run) land_run "$@" ;;
    plan) land_prepare "$@" ;;
    consumers-of) land_consumers_of "$@" ;;
    hook) land_hook "${1:-origin}" ;;
    install)
      git config core.hooksPath scripts/hooks && echo "core.hooksPath = scripts/hooks"
      # The pre-push gate holds the push's SSH connection open for minutes: keep it alive, unless
      # the user configured their own SSH command.
      if [ -z "$(git config core.sshCommand)" ]; then
        git config core.sshCommand "ssh -o ServerAliveInterval=20 -o ServerAliveCountMax=6" &&
          echo "core.sshCommand = $(git config core.sshCommand)"
      fi
      ;;
    *)
      sed -n '2,/^$/p' "$0" | sed 's/^# \{0,1\}//' >&2
      exit 2
      ;;
  esac
  exit
fi
