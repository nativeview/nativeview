#!/usr/bin/env bash
# Native test suites of the five static host runtimes (`packages/core/host-*`).
#
# Sourced by `scripts/check-all.sh` (which records each suite), or run standalone:
#   scripts/host-runtimes.sh [cxx|swift|java|dart|ts|all]   (default: all)
# Build output goes to $BUILD_ROOT (a fresh temp dir when unset); nothing is written to the repo.

HOST_RT_ROOT="${REPO_ROOT:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)}"

HOST_RUNTIME_SUITES="cxx swift java dart ts"

# shellcheck source=scripts/cmake-configure.sh
source "$(dirname "${BASH_SOURCE[0]}")/cmake-configure.sh"

# Prints the first binary suite `$1` needs that is not on PATH (status 0), or nothing (status 1).
host_runtime_missing_tool() {
  local tool
  case "$1" in
    cxx) set -- cmake ctest cargo ;;
    swift) set -- swift ;;
    java) set -- javac java ;;
    dart) set -- dart node cargo ;;  # node runs the dart2js parity build; cargo builds libnv_runtime
    ts)
      command -v node >/dev/null 2>&1 || { printf 'node'; return 0; }
      command -v tsc >/dev/null 2>&1 || command -v npx >/dev/null 2>&1 || { printf 'tsc or npx'; return 0; }
      return 1
      ;;
    *)
      printf 'unknown suite %s' "$1"
      return 0
      ;;
  esac
  for tool in "$@"; do
    command -v "$tool" >/dev/null 2>&1 || { printf '%s' "$tool"; return 0; }
  done
  return 1
}

host_runtime_has_tools() {
  ! host_runtime_missing_tool "$1" >/dev/null
}

# Every suite tests against generated ABI / table / XXH64 vector files (`nv codegen abi`); they
# are gitignored, so generate them first. `scripts/check-all.sh` runs its ABI codegen suite instead.
host_runtime_generate() {
  if ! command -v cargo >/dev/null 2>&1; then
    echo "error: cargo is needed to generate the host ABI files (nv codegen abi)" >&2
    return 1
  fi
  (cd "$HOST_RT_ROOT" && cargo run --locked -q -p nativeview-xtask -- codegen abi >/dev/null)
}

# Java sources under `$1`, NUL-separated (safe for paths with spaces or newlines).
host_runtime_java_sources() {
  find "$1" -name '*.java' -print0
}

# Swift sources under `$1`, NUL-separated (safe for paths with spaces or newlines).
host_runtime_swift_sources() {
  find "$1" -name '*.swift' -print0
}

# C11 + C++20 (ASan/UBSan, -Werror) and the negative-compile guards.
suite_host_cxx() {
  local dir="$BUILD_ROOT/host-cxx"
  local gen=()
  command -v ninja >/dev/null 2>&1 && gen=(-G Ninja)
  cmake_configure "$HOST_RT_ROOT/packages/core/host-cxx" "$dir" ${gen[@]+"${gen[@]}"} -DCMAKE_BUILD_TYPE=Debug -DNV_HOST_CXX_WITH_RUNTIME=ON
  cmake --build "$dir"
  ctest --test-dir "$dir" --output-on-failure
}

# Swift 6 strict concurrency, warnings as errors, debug and release (the allocation guard only means
# something optimized); plus a 32-bit `arm64_32` compile when the watchOS SDK exists.
suite_host_swift() {
  local pkg="$HOST_RT_ROOT/packages/core/host-swift"
  swift test --package-path "$pkg" --scratch-path "$BUILD_ROOT/host-swift" -Xswiftc -warnings-as-errors
  swift test -c release --package-path "$pkg" --scratch-path "$BUILD_ROOT/host-swift" -Xswiftc -warnings-as-errors
  if command -v xcrun >/dev/null 2>&1 && xcrun --sdk watchos --show-sdk-path >/dev/null 2>&1; then
    local src swift_sources=()
    while IFS= read -r -d '' src; do swift_sources+=("$src"); done \
      < <(host_runtime_swift_sources "$pkg/Sources/NativeViewHost")
    xcrun --sdk watchos swiftc -target arm64_32-apple-watchos9.0 -swift-version 6 -warnings-as-errors \
      -parse-as-library -module-name NativeViewHost -wmo -c "${swift_sources[@]}" \
      -o "$BUILD_ROOT/host-swift-arm64_32.o"
  else
    echo "note: watchOS SDK not installed; arm64_32 compile check skipped"
  fi
}

# `javac --release 11 -Xlint:all -Werror`, then the plain-main suite (plus JDK 22+ FFM check).
suite_host_java() {
  local out="$BUILD_ROOT/host-java" src
  local sources=() ffm_sources=()
  mkdir -p "$out"
  while IFS= read -r -d '' src; do sources+=("$src"); done \
    < <(find "$HOST_RT_ROOT/packages/core/host-java/src" -path '*/java22/*' -prune -o -name '*.java' -print0)
  javac --release 11 -Xlint:all -Werror -d "$out" "${sources[@]}"
  if [ -d "$HOST_RT_ROOT/packages/core/host-java/src/main/java22" ]; then
    local java_major
    java_major=$(javac -version 2>&1 | sed -n 's/^javac \([0-9][0-9]*\).*/\1/p')
    if [ -n "$java_major" ] && [ "$java_major" -ge 22 ]; then
      while IFS= read -r -d '' src; do ffm_sources+=("$src"); done \
        < <(host_runtime_java_sources "$HOST_RT_ROOT/packages/core/host-java/src/main/java22")
      if [ "${#ffm_sources[@]}" -gt 0 ]; then
        javac --release 22 -Xlint:all -Werror -cp "$out" -d "$out" "${ffm_sources[@]}"
      fi
    fi
  fi
  # From the package directory, like Gradle's `test` task: fixtures resolve relative to it.
  (cd "$HOST_RT_ROOT/packages/core/host-java" && java -cp "$out" io.github.nativeview.host.HostTestMain)
}

# Analyzer (fatal infos, avoid_js_rounded_ints), VM suite, then the same suite compiled to JS on node.
# Runs in a source copy under $BUILD_ROOT: pub writes `.dart_tool/` and `pubspec.lock`, and the
# developer's own copies in the repo must stay untouched.
# Builds libnv_runtime (cdylib) plus the kitchen-sink and echo fixture app modules it attaches
# and exports their paths as NV_RUNTIME_LIB / NV_KITCHEN_SINK_LIB / NV_HOST_FIXTURE_APP_LIB for
# the Dart and Flutter FFI suites.
host_runtime_ffi_libs() {
  local target_dir="${CARGO_TARGET_DIR:-$HOST_RT_ROOT/target}/debug"
  local dylib
  case "$(uname -s)" in
    Darwin) dylib=dylib ;;
    *) dylib=so ;;
  esac
  (cd "$HOST_RT_ROOT" && cargo build --locked -p nativeview-runtime-cdylib -p nativeview-example-kitchen-sink -p nativeview-host-fixtures) || return 1
  export NV_RUNTIME_LIB="$target_dir/libnv_runtime.$dylib"
  export NV_KITCHEN_SINK_LIB="$target_dir/libnativeview_example_kitchen_sink.$dylib"
  export NV_HOST_FIXTURE_APP_LIB="$target_dir/libnativeview_host_fixture_app.$dylib"
}

suite_host_dart() {
  local work="$BUILD_ROOT/dart-ws"
  local host="$work/packages/core/host-dart"
  rm -rf "$work"
  mkdir -p "$host"
  cat >"$work/pubspec.yaml" <<'EOF'
name: _nativeview_host_dart_test_ws
publish_to: none
environment:
  sdk: ^3.6.0
workspace:
  - packages/core/host-dart
EOF
  (cd "$HOST_RT_ROOT/packages/core/host-dart" && tar cf - --exclude .dart_tool --exclude pubspec.lock --exclude build .) \
    | (cd "$host" && tar xf -)
  host_runtime_ffi_libs || return 1
  (
    cd "$host"
    dart pub get --offline
    dart analyze --fatal-infos
    dart run --enable-asserts test/host_test.dart
    dart run --enable-asserts test/runtime_session_test.dart
    dart compile js -O2 -o "$BUILD_ROOT/host-dart-web.js" test/web_parity_entry.dart
    node "$BUILD_ROOT/host-dart-web.js"
  )
  # Pure-Dart module leaves: VM + dart2js parity offline (zero pub.dev dependencies).
  local mod pkg mod_dir extra_pkg
  for mod in canvas svg blur charts date-text gauge progress toggle media-fit image text-input; do
    pkg="nativeview_${mod//-/_}_dart"
    mod_dir="$work/packages/modules/$mod/dart"
    mkdir -p "$mod_dir/.dart_tool"
    (cd "$HOST_RT_ROOT/packages/modules/$mod/dart" && tar cf - --exclude .dart_tool --exclude pubspec.lock --exclude build .) \
      | (cd "$mod_dir" && tar xf -)
    extra_pkg=""
    if [ "$mod" = "image" ]; then
      extra_pkg=',
    { "name": "nativeview_media_fit_dart", "rootUri": "../../../media-fit/dart/", "packageUri": "lib/", "languageVersion": "3.6" }'
    fi
    cat >"$mod_dir/.dart_tool/package_config.json" <<EOF
{
  "configVersion": 2,
  "packages": [
    { "name": "$pkg", "rootUri": "../", "packageUri": "lib/", "languageVersion": "3.6" },
    { "name": "nativeview_host", "rootUri": "../../../../core/host-dart/", "packageUri": "lib/", "languageVersion": "3.6" }${extra_pkg}
  ]
}
EOF
    (
      cd "$mod_dir"
      dart run --enable-asserts test/web_parity_entry.dart --vm
      dart compile js -O2 -o "$BUILD_ROOT/${pkg}-web.js" test/web_parity_entry.dart
      node "$BUILD_ROOT/${pkg}-web.js"
    )
  done
}

host_runtime_tsc() {
  if command -v tsc >/dev/null 2>&1; then
    tsc --noEmit -p "$1"
  else
    npx -y -p typescript@5.9 tsc --noEmit -p "$1"
  fi
}

# node:test suites, then `tsc --noEmit` (PATH `tsc`, else TypeScript via npx), of `host-ts` and of
# every module npm package with tests (`packages/modules/*/js/test`), whose `@nativeview/host`
# resolves to the host-ts sources through `test/resolve_source.mjs`.
suite_host_ts() {
  local pkg="$HOST_RT_ROOT/packages/core/host-ts" mod
  node --test "$pkg"/test/*.test.ts
  host_runtime_tsc "$pkg/tsconfig.json"
  for mod in "$HOST_RT_ROOT"/packages/modules/*/js; do
    [ -d "$mod/test" ] || continue
    node --import "$pkg/test/resolve_source.mjs" --test "$mod"/test/*.test.ts
    host_runtime_tsc "$mod/tsconfig.json"
  done
}

if [ "${BASH_SOURCE[0]}" = "$0" ]; then
  set -euo pipefail
  if [ -z "${BUILD_ROOT:-}" ]; then
    BUILD_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/nv-host-runtimes.XXXXXX")"
    trap 'rm -rf "$BUILD_ROOT"' EXIT  # we created it, so we remove it (also on failure)
  fi
  [ "$#" -eq 0 ] && set -- all
  suites=()
  for arg in "$@"; do
    if [ "$arg" = "all" ]; then
      # shellcheck disable=SC2206
      suites+=($HOST_RUNTIME_SUITES)
    else
      # Exact names only: a substring test would accept "cxx swift" as one argument.
      case "$arg" in
        cxx | swift | java | dart | ts) suites+=("$arg") ;;
        *)
          echo "error: unknown suite '$arg' (expected: $HOST_RUNTIME_SUITES all)" >&2
          exit 2
          ;;
      esac
    fi
  done
  for s in "${suites[@]}"; do
    if missing="$(host_runtime_missing_tool "$s")"; then
      echo "error: host-$s needs '$missing', which is not on PATH" >&2
      exit 1
    fi
  done
  host_runtime_generate
  for s in "${suites[@]}"; do
    printf '\n== host-%s ==\n' "$s"
    "suite_host_$s"
  done
fi
