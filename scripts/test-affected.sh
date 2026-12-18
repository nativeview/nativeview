#!/usr/bin/env bash
# The workspace tests a change affects (`nv-repo affected`, packages/tools/repo-tools/src/dev/affected/mod.rs:
# the owners of the changed files, their reverse dependencies and the packages reading them; `ALL`
# selects every package) through nextest, which runs test binaries in parallel, then the doctests of
# those packages through rustdoc. The build stays workspace-wide, so no feature set differs from
# Clippy's or the full gate's.
#
# Every stage runs even when an earlier one fails, and the end lists each failed stage (exit 1): one
# red must not hide the others. A workspace-wide test build that fails (a compile error anywhere, often
# in a package the change does not touch) is retried with only the affected packages, so their tests
# still run and report.
#
#   scripts/test-affected.sh --files <path>...       the paths a change touched (.pi/land.json: the
#                                                     harness's `test_changed` and its verifier)
#   scripts/test-affected.sh --all                   every package
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
# shellcheck source=scripts/lib/repo-tool.sh
source "$root/scripts/lib/repo-tool.sh"
usage() { echo "usage: scripts/test-affected.sh --files <path>... | --all" >&2; exit 2; }
files=()
case "${1:-}" in
  --files) [ "$#" -gt 1 ] || usage; shift; files=("$@"); since="the given paths"; affected="$(repo_tool affected "$@")" ;;
  --all) [ "$#" -eq 1 ] || usage; affected=ALL ;;
  *) usage ;;
esac
failed=()
# `stage <name> <command>...`: runs it, records a failure and goes on; its exit code is in `$stage_code`.
stage() {
  local name="$1"; shift
  stage_code=0
  "$@" || stage_code=$?
  [ "$stage_code" -eq 0 ] || failed+=("$name (exit $stage_code): $*")
}
finish() {
  [ "${#failed[@]}" -gt 0 ] || exit 0
  printf '[affected] %d failed stage(s):\n' "${#failed[@]}" >&2
  printf '  - %s\n' "${failed[@]}" >&2
  exit 1
}
# The cdylibs the native-host tests load: their leaves have `test = false`, only a build links them.
stage "host cdylibs" nv_cargo build --locked -p nativeview-example-kitchen-sink -p nativeview-studio-workspace
# Standalone `packages/modules/<cap>/example/Cargo.toml` crates are excluded from the root
# workspace; check any touched module's example with one shared target dir so examples never rot.
if [ "${#files[@]}" -gt 0 ]; then
  stage "affected module examples" bash "$root/scripts/check-module-examples.sh" --files "${files[@]}"
  stage "affected module SDK tests" bash "$root/scripts/module-sdk-tests.sh" --files "${files[@]}"
fi
if [ "$affected" = ALL ] && [ "${LAND_RUNNER:-}" = test_changed ]; then
  # An agent never runs the whole workspace (a lockfile or toolchain change selects ALL): build every
  # test binary; the land verifier runs them all on main after the landing.
  echo "[affected] every package is affected: building the workspace's tests; the land verifier runs them on main"
  stage "workspace test build" nv_cargo nextest run --locked --workspace --exclude nativeview-arch-invariants --no-run
  finish
fi
if [ "$affected" = ALL ]; then
  echo "[affected] workspace tests: all packages"
  stage "workspace tests" nv_cargo nextest run --locked --workspace --exclude nativeview-arch-invariants --no-fail-fast
  stage "workspace doctests" nv_cargo test --locked --workspace --exclude nativeview-arch-invariants --doc
  finish
fi
filter="" pkgs=() doc_pkgs=() count=0
while IFS="$(printf '\t')" read -r name doctests; do
  [ -n "$name" ] && [ "$name" != nativeview-arch-invariants ] || continue
  filter="${filter:+$filter | }package(=$name)"
  pkgs+=(-p "$name")
  count=$((count + 1))
  [ "$doctests" != 1 ] || doc_pkgs+=(-p "$name")
done <<LIST
$affected
LIST
if [ "$count" -eq 0 ]; then
  echo "[affected] workspace tests: no package affected by $since"
  finish
fi
max_local="${NV_TEST_CHANGED_MAX_PKGS:-24}"
if [ "${LAND_RUNNER:-}" = test_changed ] && [ "$count" -gt "$max_local" ]; then
  # Core-crate edits can fan out to 80-100+ transitive packages; running every GPU/desktop
  # test binary locally during `test_changed` saturates developer machines. Build-check the
  # affected tests here and let the land verifier execute the full fan-out once on main.
  printf '[affected] %d affected packages (> %d cap for local test_changed): compiling affected tests only; the land verifier runs them on main\n' "$count" "$max_local"
  stage "affected test build" nv_cargo nextest run --locked --workspace --exclude nativeview-arch-invariants --no-run -E "$filter"
  finish
fi
printf '[affected] workspace tests: %d affected packages by %s\n' "$count" "$since"
stage "affected tests" nv_cargo nextest run --locked --workspace --exclude nativeview-arch-invariants --no-fail-fast --no-tests=pass -E "$filter"
# nextest's exit code 101: the build failed, no test ran. Build only the affected packages (their own
# feature set, so mostly a rebuild) to still run their tests: a compile error elsewhere stays reported.
if [ "$stage_code" -eq 101 ]; then
  echo "[affected] the workspace-wide test build failed: building only the affected packages" >&2
  stage "affected tests (affected packages only)" nv_cargo nextest run --locked --no-fail-fast --no-tests=pass "${pkgs[@]}"
fi
# `--doc` on a package without a doctest-capable lib target is an error, not a no-op.
[ "${#doc_pkgs[@]}" -eq 0 ] || stage "affected doctests" nv_cargo test --locked --doc "${doc_pkgs[@]}"
finish
