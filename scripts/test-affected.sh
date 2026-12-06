#!/usr/bin/env bash
# The workspace tests a change affects (`nv-repo affected`, packages/tools/repo-tools/src/dev/affected.rs:
# the owners of the changed files, their reverse dependencies and the packages reading them; `ALL`
# selects every package) through nextest, which runs test binaries in parallel, then the doctests of
# those packages through rustdoc. The build stays workspace-wide, so no feature set differs from
# Clippy's or the full gate's.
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
case "${1:-}" in
  --files) [ "$#" -gt 1 ] || usage; shift; since="the given paths"; affected="$(repo_tool affected "$@")" ;;
  --all) [ "$#" -eq 1 ] || usage; affected=ALL ;;
  *) usage ;;
esac
# The cdylibs the native-host tests load: their leaves have `test = false`, only a build links them.
cargo build --locked -p nativeview-example-kitchen-sink -p nativeview-studio-workspace
if [ "$affected" = ALL ] && [ "${LAND_RUNNER:-}" = test_changed ]; then
  # An agent never runs the whole workspace (a lockfile or toolchain change selects ALL): build every
  # test binary; the land verifier runs them all on main after the landing.
  echo "[affected] every package is affected: building the workspace's tests; the land verifier runs them on main"
  cargo nextest run --locked --workspace --exclude nativeview-arch-invariants --no-run
  exit
fi
if [ "$affected" = ALL ]; then
  echo "[affected] workspace tests: all packages"
  cargo nextest run --locked --workspace --exclude nativeview-arch-invariants --no-fail-fast
  cargo test --locked --workspace --exclude nativeview-arch-invariants --doc
  exit
fi
filter="" doc_pkgs=() count=0
while IFS="$(printf '\t')" read -r name doctests; do
  [ -n "$name" ] && [ "$name" != nativeview-arch-invariants ] || continue
  filter="${filter:+$filter | }package(=$name)"
  count=$((count + 1))
  [ "$doctests" != 1 ] || doc_pkgs+=(-p "$name")
done <<LIST
$affected
LIST
if [ "$count" -eq 0 ]; then
  echo "[affected] workspace tests: no package affected by $since"
  exit 0
fi
printf '[affected] workspace tests: %d affected packages by %s\n' "$count" "$since"
cargo nextest run --locked --workspace --exclude nativeview-arch-invariants --no-fail-fast --no-tests=pass -E "$filter"
# `--doc` on a package without a doctest-capable lib target is an error, not a no-op.
[ "${#doc_pkgs[@]}" -eq 0 ] || cargo test --locked --doc "${doc_pkgs[@]}"
