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

nv_local_cpu_count() {
  if command -v sysctl >/dev/null 2>&1; then
    sysctl -n hw.logicalcpu 2>/dev/null || echo 8
  elif command -v nproc >/dev/null 2>&1; then
    nproc 2>/dev/null || echo 8
  else
    echo 8
  fi
}

# Outside CI, cap local build/test concurrency and run at nice +10 so WindowServer,
# interactive shells, and IDEs stay responsive even when multiple agents work at once.
nv_apply_local_resource_caps() {
  [ -z "${CI:-}" ] || return 0
  local cpus half third
  cpus="$(nv_local_cpu_count)"
  half=$(( cpus / 2 ))
  [ "$half" -ge 2 ] || half=2
  third=$(( cpus / 3 ))
  [ "$third" -ge 2 ] || third=2
  [ "$third" -le 4 ] || third=4
  : "${CARGO_BUILD_JOBS:=$half}"
  : "${NEXTEST_TEST_THREADS:=$third}"
  export CARGO_BUILD_JOBS NEXTEST_TEST_THREADS
}

nv_run_nice() {
  if [ -z "${CI:-}" ] && [ "${NV_NO_NICE:-0}" != "1" ] && command -v nice >/dev/null 2>&1; then
    nice -n 10 "$@"
  else
    "$@"
  fi
}

nv_cargo() {
  nv_apply_local_resource_caps
  if nv_use_flint "${1:-}"; then
    if [ "${NV_FLINT_BACKEND:-0}" = "1" ]; then
      nv_run_nice flint "$@"
    else
      local tc
      tc="$(nv_pinned_toolchain)"
      if [ -n "$tc" ]; then
        nv_run_nice flint "+$tc" --llvm "$@"
      else
        nv_run_nice flint --llvm "$@"
      fi
    fi
  else
    nv_run_nice cargo "$@"
  fi
}

nv_cargo_exec() {
  nv_apply_local_resource_caps
  local prefix=()
  if [ -z "${CI:-}" ] && [ "${NV_NO_NICE:-0}" != "1" ] && command -v nice >/dev/null 2>&1; then
    prefix=(nice -n 10)
  fi
  if nv_use_flint "${1:-}"; then
    if [ "${NV_FLINT_BACKEND:-0}" = "1" ]; then
      exec "${prefix[@]}" flint "$@"
    else
      local tc
      tc="$(nv_pinned_toolchain)"
      if [ -n "$tc" ]; then
        exec "${prefix[@]}" flint "+$tc" --llvm "$@"
      else
        exec "${prefix[@]}" flint --llvm "$@"
      fi
    fi
  else
    exec "${prefix[@]}" cargo "$@"
  fi
}
