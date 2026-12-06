#!/usr/bin/env bash
# The workspace tests a change affects (scripts/check_affected.py: the owners of the changed files,
# their reverse dependencies and the packages reading them; `ALL` selects every package) through
# nextest, which runs test binaries in parallel, then the doctests of those packages through rustdoc.
# The build stays workspace-wide, so no feature set differs from Clippy's or the full gate's.
#
#   scripts/test-affected.sh --files <path>...       the paths a change touched (.pi/land.json: the
#                                                     harness's `test_changed` and its verifier)
#   scripts/test-affected.sh --diff <base> <tree>    what differs between two tree-ishes (check-all --quick)
#   scripts/test-affected.sh --all                   every package (no base to compare with)
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
usage() { echo "usage: scripts/test-affected.sh --files <path>... | --diff <base> <tree> | --all" >&2; exit 2; }
case "${1:-}" in
  --files) [ "$#" -gt 1 ] || usage; since="the given paths"; affected="$(python3 scripts/check_affected.py "$root" "$@")" ;;
  --diff) [ "$#" -eq 3 ] || usage; since="the change since ${2:0:12}"; affected="$(python3 scripts/check_affected.py "$root" "$2" "$3")" ;;
  --all) affected=ALL ;;
  *) usage ;;
esac
# The cdylibs the native-host tests load: their leaves have `test = false`, only a build links them.
cargo build --locked -p nativeview-example-kitchen-sink -p nativeview-studio-workspace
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
