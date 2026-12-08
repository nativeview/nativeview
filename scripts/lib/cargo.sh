# Shared Cargo wrapper for local repository scripts.
# Outside CI (unless `NV_NO_FLINT=1`), when `flint` is on PATH, routes Cargo and
# `cargo nextest` invocations through `flint +<pinned-toolchain> --llvm` so builds
# share the machine-wide APFS/CoW store and cross-process CPU slot scheduler
# without hitting `kache` hangs/incremental-dir corruption. Set `NV_FLINT_BACKEND=1`
# to use flint's native codegen backend instead of `--llvm`.

NV_CARGO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
_NV_FLINT_NEXTEST=""

nv_pinned_toolchain() {
  if [ -n "${NV_RUST_TOOLCHAIN:-}" ]; then
    printf '%s\n' "$NV_RUST_TOOLCHAIN"
    return
  fi
  local file="$NV_CARGO_ROOT/rust-toolchain.toml"
  if [ -f "$file" ]; then
    sed -nE 's/^[[:space:]]*channel[[:space:]]*=[[:space:]]*"([^"]+)".*/\1/p' "$file" | head -n 1
  fi
}

nv_flint_supports_nextest() {
  if [ -z "$_NV_FLINT_NEXTEST" ]; then
    if flint --help 2>&1 | grep -q 'nextest'; then
      _NV_FLINT_NEXTEST=1
    else
      _NV_FLINT_NEXTEST=0
    fi
  fi
  [ "$_NV_FLINT_NEXTEST" = "1" ]
}

nv_use_flint() {
  [ -z "${CI:-}" ] && [ "${NV_NO_FLINT:-0}" != "1" ] && command -v flint >/dev/null 2>&1 || return 1
  if [ "${1:-}" = "nextest" ] && ! nv_flint_supports_nextest; then
    return 1
  fi
  return 0
}

nv_cargo() {
  if nv_use_flint "${1:-}"; then
    if [ "${NV_FLINT_BACKEND:-0}" = "1" ]; then
      flint "$@"
    else
      local tc
      tc="$(nv_pinned_toolchain)"
      if [ -n "$tc" ]; then
        flint "+$tc" --llvm "$@"
      else
        flint --llvm "$@"
      fi
    fi
  else
    cargo "$@"
  fi
}

nv_cargo_exec() {
  if nv_use_flint "${1:-}"; then
    if [ "${NV_FLINT_BACKEND:-0}" = "1" ]; then
      exec flint "$@"
    else
      local tc
      tc="$(nv_pinned_toolchain)"
      if [ -n "$tc" ]; then
        exec flint "+$tc" --llvm "$@"
      else
        exec flint --llvm "$@"
      fi
    fi
  else
    exec cargo "$@"
  fi
}
