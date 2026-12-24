# Shared Cargo entry point for local repository scripts: whatever `cargo` is on PATH, niced and with
# bounded test threads outside CI. Build parallelism is not capped here: a machine-wide accelerator
# (a `cargo` shim such as flint's) shares one CPU budget and one store between every worktree, which
# only works while scripts and agents go through the same `cargo`.

nv_local_cpu_count() {
  if command -v sysctl >/dev/null 2>&1; then
    sysctl -n hw.logicalcpu 2>/dev/null || echo 8
  elif command -v nproc >/dev/null 2>&1; then
    nproc 2>/dev/null || echo 8
  else
    echo 8
  fi
}

# Outside CI, cap local test concurrency and run at nice +10 so WindowServer,
# interactive shells, and IDEs stay responsive even when multiple agents work at once.
nv_apply_local_resource_caps() {
  [ -z "${CI:-}" ] || return 0
  local cpus third
  cpus="$(nv_local_cpu_count)"
  third=$(( cpus / 3 ))
  [ "$third" -ge 2 ] || third=2
  [ "$third" -le 4 ] || third=4
  : "${NEXTEST_TEST_THREADS:=$third}"
  export NEXTEST_TEST_THREADS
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
  nv_run_nice cargo "$@"
}

nv_cargo_exec() {
  nv_apply_local_resource_caps
  if [ -z "${CI:-}" ] && [ "${NV_NO_NICE:-0}" != "1" ] && command -v nice >/dev/null 2>&1; then
    exec nice -n 10 cargo "$@"
  else
    exec cargo "$@"
  fi
}
