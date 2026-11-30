# shellcheck shell=bash
# `cmake_configure <source-dir> <build-dir> [cmake args...]`: `cmake -S <source-dir> -B <build-dir>`
# after discarding a build dir whose `CMakeCache.txt` was generated for another source tree.
#
# Every CMake-based suite configures through it. A build dir reused from another checkout (a shared
# `$BUILD_ROOT` across worktrees) keeps that checkout's `CMAKE_HOME_DIRECTORY`: CMake refuses to
# reconfigure it, and a caller that misses the failure then runs `cmake --build` on the other
# worktree's headers and its `cargo build` into the shared target dir. The build dir is a cache, so
# discarding it costs only a rebuild.
cmake_configure() {
  local src="$1" dir="$2"
  shift 2
  local owner
  if [ -f "$dir/CMakeCache.txt" ]; then
    owner="$(sed -n 's/^CMAKE_HOME_DIRECTORY:INTERNAL=//p' "$dir/CMakeCache.txt")"
    if [ -z "$owner" ] || [ "$(cmake_physical_dir "$owner")" != "$(cmake_physical_dir "$src")" ]; then
      echo "note: $dir was configured for '${owner:-<unknown source>}'; discarding it to configure $src" >&2
      rm -rf "$dir"
    fi
  fi
  # ccache keys on content, so a build dir that hops between commits (the landing gate's snapshot,
  # a rebased branch) recompiles only translation units it has never seen. Caller args come last
  # and may override it. Without ccache, a launcher cached by an earlier configure is dropped.
  local launcher=() lang
  for lang in C CXX OBJC OBJCXX; do
    if command -v ccache >/dev/null 2>&1; then
      launcher+=("-DCMAKE_${lang}_COMPILER_LAUNCHER=ccache")
    else
      launcher+=("-UCMAKE_${lang}_COMPILER_LAUNCHER")
    fi
  done
  cmake -S "$src" -B "$dir" ${launcher[@]+"${launcher[@]}"} "$@"
}

# Symlink-free absolute path of an existing directory, else the path unchanged (a deleted worktree
# never equals an existing source dir).
cmake_physical_dir() {
  (cd "$1" 2>/dev/null && pwd -P) || printf '%s\n' "$1"
}
