#!/usr/bin/env bash
# Runs one cargo subcommand over the packages a change affects (`nv-repo affected`, the same
# selection as scripts/test-affected.sh: a Cargo.lock / Cargo.toml change selects what its diff
# against the base changed, a workspace-wide setting selects every package).
#
#   scripts/cargo-affected.sh --files <path>... -- <subcommand> [args...]
#   e.g. scripts/cargo-affected.sh --files Cargo.lock -- clippy --locked --all-targets -- -D warnings
#
# The package selection (`--workspace`, or one `-p` per affected package) goes right after the
# subcommand; nothing runs when no package is affected.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
# shellcheck source=scripts/lib/repo-tool.sh
source "$root/scripts/lib/repo-tool.sh"
usage() { echo "usage: scripts/cargo-affected.sh --files <path>... -- <subcommand> [args...]" >&2; exit 2; }
[ "${1:-}" = --files ] || usage
shift
files=()
while [ "$#" -gt 0 ] && [ "$1" != -- ]; do files+=("$1"); shift; done
[ "${#files[@]}" -gt 0 ] && [ "${1:-}" = -- ] && [ "$#" -gt 1 ] || usage
shift
sub="$1"
shift
affected="$(repo_tool affected "${files[@]}")"
if [ "$affected" = ALL ]; then
  echo "[cargo-affected] cargo $sub: every package"
  nv_cargo_exec "$sub" --workspace "$@"
fi
pkgs=()
while IFS="$(printf '\t')" read -r name _; do
  [ -n "$name" ] && pkgs+=(-p "$name")
done <<LIST
$affected
LIST
if [ "${#pkgs[@]}" -eq 0 ]; then
  echo "[cargo-affected] cargo $sub: no package affected"
  exit 0
fi
printf '[cargo-affected] cargo %s: %d affected packages\n' "$sub" "$(( ${#pkgs[@]} / 2 ))"
nv_cargo_exec "$sub" "${pkgs[@]}" "$@"
