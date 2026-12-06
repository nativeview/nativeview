#!/usr/bin/env bash
# Lints and tests the workspace packages owning the given files (repo-relative or absolute): each
# file's nearest `Cargo.toml` with a `[package]` (package names differ from directory names, and
# crates nest at any depth). `.pi/land.json` runs it for an agent's changed files (`test_changed`).
# Files outside every package are ignored. Doctests and the reverse dependencies run in CI.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

# The `[package]` name of manifest `$1`, or nothing (a virtual workspace manifest).
package_name() {
  awk '/^\[/ { in_pkg = ($0 == "[package]") } in_pkg && /^name *=/ { gsub(/^name *= *"|".*$/, ""); print; exit }' "$1"
}

packages=()
for file in "$@"; do
  dir="$(dirname "${file#"$REPO_ROOT"/}")"
  while [ "$dir" != "." ] && [ "$dir" != "/" ]; do
    if [ -f "$dir/Cargo.toml" ]; then
      name="$(package_name "$dir/Cargo.toml")"
      if [ -n "$name" ]; then
        case " ${packages[*]-} " in *" $name "*) ;; *) packages+=("$name") ;; esac
        break
      fi
    fi
    dir="$(dirname "$dir")"
  done
done

if [ "${#packages[@]}" -eq 0 ]; then
  echo "test-crates: no workspace package owns the given files"
  exit 0
fi
args=()
for name in "${packages[@]}"; do args+=(-p "$name"); done
echo "test-crates: ${packages[*]}"
cargo clippy --locked "${args[@]}" --all-targets -- -D warnings
if command -v cargo-nextest >/dev/null 2>&1; then
  # The scaffold roundtrip (minutes) runs in `scripts/check-all.sh --only scaffold`.
  cargo nextest run --locked "${args[@]}" --no-fail-fast --no-tests=pass -E 'not binary(module_scaffold_roundtrip)'
else
  cargo test --locked "${args[@]}" --no-fail-fast
fi
