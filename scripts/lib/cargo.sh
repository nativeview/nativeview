# Shared Cargo wrapper for local repository scripts.
# Outside CI (unless `NV_NO_FORGE=1`), when `forge` is on PATH, routes Cargo
# invocations through `forge +<pinned-toolchain>` (native LLVM-free backend +
# BLAKE3 CoW shared store + memory-aware scheduler, bypassing `kache`). Set
# `NV_FORGE_LLVM=1` to compile with LLVM (`--llvm`) while keeping Forge's store.

NV_CARGO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
_NV_FORGE_NEXTEST=""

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

nv_forge_supports_nextest() {
  if [ -z "$_NV_FORGE_NEXTEST" ]; then
    if forge --help 2>&1 | grep -q 'nextest'; then
      _NV_FORGE_NEXTEST=1
    else
      _NV_FORGE_NEXTEST=0
    fi
  fi
  [ "$_NV_FORGE_NEXTEST" = "1" ]
}

nv_use_forge() {
  [ -z "${CI:-}" ] && [ "${NV_NO_FORGE:-0}" != "1" ] && command -v forge >/dev/null 2>&1 || return 1
  if [ "${1:-}" = "nextest" ] && ! nv_forge_supports_nextest; then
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
  if nv_use_forge "${1:-}"; then
    local tc args=()
    tc="$(nv_pinned_toolchain)"
    [ -n "$tc" ] && args+=("+$tc")
    [ "${NV_FORGE_LLVM:-0}" = "1" ] && args+=(--llvm)
    nv_run_nice forge "${args[@]}" "$@"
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
  if nv_use_forge "${1:-}"; then
    local tc args=()
    tc="$(nv_pinned_toolchain)"
    [ -n "$tc" ] && args+=("+$tc")
    [ "${NV_FORGE_LLVM:-0}" = "1" ] && args+=(--llvm)
    exec "${prefix[@]}" forge "${args[@]}" "$@"
  else
    exec "${prefix[@]}" cargo "$@"
  fi
}
