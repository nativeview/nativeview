#!/usr/bin/env bash
# Compiles standalone `packages/modules/*/example/Cargo.toml` crates using one shared Cargo target
# directory (`<target>/module-examples`) so examples never silently rot and never create 42 separate
# `target/` directories. Checks native `--all-targets` and, when `wasm32-unknown-unknown` is
# installed and the manifest declares a `web` feature, `--features web --target wasm32-unknown-unknown`.
#
#   scripts/check-module-examples.sh [--no-web] --all
#   scripts/check-module-examples.sh [--no-web] --files <path>...
#   scripts/check-module-examples.sh [--no-web] <cap>...
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
# shellcheck source=scripts/lib/cargo.sh
source "$root/scripts/lib/cargo.sh"

usage() {
  echo "usage: scripts/check-module-examples.sh [--no-web] (--all | --files <path>... | <cap>...)" >&2
  exit 2
}

want_web=1
if [ "${1:-}" = "--no-web" ]; then
  want_web=0
  shift
fi

[ "$#" -gt 0 ] || usage

caps=()
seen=""
add_cap() {
  local cap="$1"
  [ -n "$cap" ] || return 0
  [ -f "$root/packages/modules/$cap/example/Cargo.toml" ] || return 0
  case " $seen " in
    *" $cap "*) return 0 ;;
  esac
  seen="$seen $cap"
  caps+=("$cap")
}

case "$1" in
  --all)
    [ "$#" -eq 1 ] || usage
    for manifest in packages/modules/*/example/Cargo.toml; do
      [ -f "$manifest" ] || continue
      cap="${manifest#packages/modules/}"
      cap="${cap%/example/Cargo.toml}"
      add_cap "$cap"
    done
    ;;
  --files)
    shift
    [ "$#" -gt 0 ] || usage
    for raw in "$@"; do
      rel="${raw#"$root"/}"
      rel="${rel#./}"
      case "$rel" in
        packages/modules/*/*)
          rest="${rel#packages/modules/}"
          add_cap "${rest%%/*}"
          ;;
      esac
    done
    ;;
  -*)
    usage
    ;;
  *)
    for cap in "$@"; do
      if [ ! -f "$root/packages/modules/$cap/example/Cargo.toml" ]; then
        echo "error: no module example at packages/modules/$cap/example/Cargo.toml" >&2
        exit 2
      fi
      add_cap "$cap"
    done
    ;;
esac

if [ "${#caps[@]}" -eq 0 ]; then
  exit 0
fi

base_target="${CARGO_TARGET_DIR:-$root/target}"
case "$base_target" in
  */module-examples) target_dir="$base_target" ;;
  *) target_dir="$base_target/module-examples" ;;
esac

check_web=0
if [ "$want_web" -eq 1 ] && command -v rustup >/dev/null 2>&1 \
  && rustup target list --installed 2>/dev/null | grep -qx 'wasm32-unknown-unknown'; then
  check_web=1
fi

printf '[module-examples] checking %d module example(s) (target-dir: %s, web: %s)\n' \
  "${#caps[@]}" "$target_dir" "$([ "$check_web" -eq 1 ] && echo on || echo off)"

tmp_locks=()
cleanup_locks() {
  local lock
  for lock in ${tmp_locks[@]+"${tmp_locks[@]}"}; do
    rm -f "$lock"
  done
}
trap cleanup_locks EXIT

failed=()
for cap in "${caps[@]}"; do
  ex_dir="packages/modules/$cap/example"
  manifest="$ex_dir/Cargo.toml"
  lock_file="$ex_dir/Cargo.lock"
  created_lock=0
  if [ ! -f "$lock_file" ] && [ -f "$root/Cargo.lock" ]; then
    if ( set -C; cat "$root/Cargo.lock" > "$lock_file" ) 2>/dev/null; then
      tmp_locks+=("$lock_file")
      created_lock=1
    fi
  fi

  rc=0
  nv_cargo check --manifest-path "$manifest" --all-targets --target-dir "$target_dir" || rc=$?
  [ "$rc" -eq 0 ] || failed+=("$cap native (exit $rc)")

  if [ "$check_web" -eq 1 ] && grep -qE '^[[:space:]]*web[[:space:]]*=' "$manifest"; then
    wrc=0
    nv_cargo check --manifest-path "$manifest" --features web --target wasm32-unknown-unknown --all-targets --target-dir "$target_dir" || wrc=$?
    [ "$wrc" -eq 0 ] || failed+=("$cap web/wasm32 (exit $wrc)")
  fi

  if [ "$created_lock" -eq 1 ] && [ -f "$lock_file" ]; then
    rm -f "$lock_file"
  fi
done

if [ "${#failed[@]}" -gt 0 ]; then
  printf '[module-examples] %d failed check(s):\n' "${#failed[@]}" >&2
  printf '  - %s\n' "${failed[@]}" >&2
  exit 1
fi
