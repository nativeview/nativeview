# shellcheck shell=bash
# Shared convention-based discovery & execution of multi-language module SDK client tests and
# compiled examples under `packages/modules/<cap>/`.
#
# Conventions (zero per-module registration lists):
#   cxx   - `packages/modules/<cap>/cxx/tests/{client,client_test}.cpp` (+ `client_*.cpp`, `*_client_test.cpp`)
#           `packages/modules/<cap>/examples/cpp/main.cpp`
#   swift - `packages/modules/<cap>/apple/Tests/*/*Client*.swift` (with root `Package.swift`)
#           `packages/modules/<cap>/examples/swift/Package.swift`
#   java  - `packages/modules/<cap>/android/src/test/kotlin/**/*ClientTest.kt` (batched Gradle)
#           `packages/modules/<cap>/examples/kotlin/Main.kt` (desktop JVM via kotlinc + java)
#   dart  - `packages/modules/<cap>/dart/test/web_parity_entry.dart` (pure-Dart VM + dart2js)
#           `packages/modules/<cap>/dart/test/*client*_test.dart` (dart analyze + dart test)
#           `packages/modules/<cap>/examples/dart/main.dart`
#   ts    - `packages/modules/<cap>/{js,ts}/test/*.test.ts` (node --test + tsc --noEmit)
#           `packages/modules/<cap>/examples/typescript/main.ts` (node + tsc --noEmit)

MODULE_SDK_ROOT="${HOST_RT_ROOT:-${REPO_ROOT:-$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)}}"
# shellcheck source=scripts/lib/repo-tool.sh
source "$MODULE_SDK_ROOT/scripts/lib/repo-tool.sh"
# shellcheck source=scripts/cmake-configure.sh
source "$MODULE_SDK_ROOT/scripts/cmake-configure.sh"

_MSDK_META_ROWS=""
_MSDK_BUILT_SPEC_PKGS=" "

# Loads `<pkg>\t<crate_rel>\t<slug>\t<is_spec>` rows from Cargo metadata (`nv-repo spec-crates --all-sdk`),
# cached once per shell invocation (zero `packages/modules/*` directory globs).
_msdk_load_metadata() {
  if [ -n "$_MSDK_META_ROWS" ]; then
    return 0
  fi
  _MSDK_META_ROWS="$(root="$MODULE_SDK_ROOT" repo_tool spec-crates --all-sdk)" || return 1
}

_msdk_cap_field() {
  local want="$1" col="$2" pkg rel slug is_spec
  _msdk_load_metadata || return 1
  while IFS="$(printf '\t')" read -r pkg rel slug is_spec; do
    if [ "$slug" = "$want" ]; then
      case "$col" in
        1) printf '%s\n' "$pkg" ;;
        2) printf '%s\n' "$rel" ;;
        4) printf '%s\n' "$is_spec" ;;
      esac
      return 0
    fi
  done <<< "$_MSDK_META_ROWS"
  return 1
}

_msdk_cap_pkg() { _msdk_cap_field "$1" 1; }
_msdk_cap_dir() { _msdk_cap_field "$1" 2; }
_msdk_cap_is_spec() { [ "$(_msdk_cap_field "$1" 4 2>/dev/null || echo 0)" = "1" ]; }

# Ensures each targeted spec crate's Swift/Kotlin/Dart/C++/TS bindings are fresh relative to
# `nv_spec.generated.stamp`, spec sources, and the ID scheme before foreign SDK builds run
# (fast-path stamp check via `verify-spec-stamp.mjs`; regenerates via `cargo build --locked -p`
# on drift or fails loudly when `NV_CODEGEN_CHECK=1`).
_msdk_ensure_spec_bindings() {
  _msdk_load_metadata || return 1
  local dirs=() pkgs=() pkg rel slug is_spec cap
  if [ "$#" -gt 0 ]; then
    for cap in "$@"; do
      _msdk_cap_is_spec "$cap" || continue
      pkg="$(_msdk_cap_pkg "$cap")" || continue
      rel="$(_msdk_cap_dir "$cap")" || continue
      case "$_MSDK_BUILT_SPEC_PKGS" in
        *" $pkg "*) continue ;;
      esac
      dirs+=("$rel")
      pkgs+=(-p "$pkg")
      _MSDK_BUILT_SPEC_PKGS="${_MSDK_BUILT_SPEC_PKGS}${pkg} "
    done
  else
    while IFS="$(printf '\t')" read -r pkg rel slug is_spec; do
      [ "$is_spec" = "1" ] || continue
      case "$_MSDK_BUILT_SPEC_PKGS" in
        *" $pkg "*) continue ;;
      esac
      dirs+=("$rel")
      pkgs+=(-p "$pkg")
      _MSDK_BUILT_SPEC_PKGS="${_MSDK_BUILT_SPEC_PKGS}${pkg} "
    done <<< "$_MSDK_META_ROWS"
  fi
  if [ "${#dirs[@]}" -eq 0 ]; then
    return 0
  fi
  if command -v node >/dev/null 2>&1 && [ -f "$MODULE_SDK_ROOT/scripts/lib/verify-spec-stamp.mjs" ]; then
    node "$MODULE_SDK_ROOT/scripts/lib/verify-spec-stamp.mjs" "${dirs[@]}" || return 1
  elif command -v cargo >/dev/null 2>&1; then
    (cd "$MODULE_SDK_ROOT" && cargo build --locked "${pkgs[@]}") || return 1
  fi
}

_msdk_dylib_ext() {
  case "$(uname -s)" in
    Darwin) printf 'dylib' ;;
    MINGW*|MSYS*|CYGWIN*) printf 'dll' ;;
    *) printf 'so' ;;
  esac
}

# Ensures `NV_RUNTIME_LIB` points to a built `libnv_runtime.{dylib,so}` when cargo is available.
_msdk_ensure_runtime_lib() {
  if [ -n "${NV_RUNTIME_LIB:-}" ] && [ -f "$NV_RUNTIME_LIB" ]; then
    return 0
  fi
  local target_dir="${CARGO_TARGET_DIR:-$MODULE_SDK_ROOT/target}/debug"
  local ext
  ext="$(_msdk_dylib_ext)"
  local lib="$target_dir/libnv_runtime.$ext"
  if [ ! -f "$lib" ] && command -v cargo >/dev/null 2>&1; then
    (cd "$MODULE_SDK_ROOT" && cargo build --locked -p nativeview-runtime-cdylib) || return 1
  fi
  if [ -f "$lib" ]; then
    export NV_RUNTIME_LIB="$lib"
  fi
}

# Builds the libraries the clients' live tests load: `libnv_runtime` and the library of every
# targeted Rust module (its crate has a `cdylib` feature). Exports `NV_RUNTIME_LIB`,
# `NV_<CAP>_LIB`, and `NV_<CAP>_DYLIB`. Without them each live test skips itself, so a suite that
# does not call this tests the wire codecs only ([INV:no-silent-tests]).
_msdk_ensure_live_libs() {
  _msdk_ensure_runtime_lib || return 1
  local cap var caps=() pkgs=()
  while IFS= read -r cap; do
    [ -n "$cap" ] || continue
    grep -qE '^cdylib *=' "$MODULE_SDK_ROOT/$(_msdk_cap_dir "$cap")/Cargo.toml" || continue
    var="NV_$(printf '%s' "$cap" | tr 'a-z-' 'A-Z_')_DYLIB"
    [ -z "${!var:-}" ] || continue
    caps+=("$cap")
    pkgs+=("$(_msdk_cap_pkg "$cap")")
  done < <(_msdk_caps "$@")
  [ "${#caps[@]}" -gt 0 ] || return 0
  local paths path i=0
  paths="$(cd "$MODULE_SDK_ROOT" && nv_cargo run --locked --quiet -p nativeview-xtask -- module build "${pkgs[@]}")" || return 1
  while IFS= read -r path; do
    case "$path" in
      /*|[A-Za-z]:*) ;;
      *) path="$MODULE_SDK_ROOT/$path" ;;
    esac
    var="NV_$(printf '%s' "${caps[$i]}" | tr 'a-z-' 'A-Z_')"
    export "${var}_LIB=$path" "${var}_DYLIB=$path"
    i=$((i + 1))
  done <<< "$paths"
}

# Builds the desktop JVM's `libnv_android_shell`, which the Kotlin live tests reach the runtime
# through, and exports `NV_ANDROID_SHELL_LIB`. Shares the build dir of the `android-jni` suite.
_msdk_ensure_android_shell_lib() {
  if [ -n "${NV_ANDROID_SHELL_LIB:-}" ] && [ -f "$NV_ANDROID_SHELL_LIB" ]; then
    return 0
  fi
  local dir="$BUILD_ROOT/host-java-jni" gen=()
  command -v ninja >/dev/null 2>&1 && gen=(-G Ninja)
  cmake_configure "$MODULE_SDK_ROOT/packages/core/host-java/jni" "$dir" ${gen[@]+"${gen[@]}"} || return 1
  cmake --build "$dir" --target nv_android_shell || return 1
  export NV_ANDROID_SHELL_LIB="$dir/libnv_android_shell.$(_msdk_dylib_ext)"
}

# Runs a client test command and fails it when a live test skipped itself for want of a library
# `_msdk_ensure_live_libs` builds: the tests of all languages name the library in the message.
_msdk_run_live() {
  local log="$BUILD_ROOT/live-client-test.log" rc=0
  "$@" 2>&1 | tee "$log" || rc=$?
  [ "$rc" -eq 0 ] || return "$rc"
  if grep -iE 'skip.*(cargo xtask module build|libnv_runtime|NV_RUNTIME_LIB)' "$log" >&2; then
    echo "error: the live tests above did not run although their libraries were built" >&2
    return 1
  fi
}

# Lists SDK capability slugs from Cargo metadata (filtered by optional args, sorted).
_msdk_caps() {
  _msdk_load_metadata || return 1
  if [ "$#" -gt 0 ]; then
    local cap
    for cap in "$@"; do
      if _msdk_cap_dir "$cap" >/dev/null 2>&1; then
        printf '%s\n' "$cap"
      fi
    done | LC_ALL=C sort -u
  else
    local pkg rel slug is_spec
    while IFS="$(printf '\t')" read -r pkg rel slug is_spec; do
      [ -n "$slug" ] && printf '%s\n' "$slug"
    done <<< "$_MSDK_META_ROWS" | LC_ALL=C sort -u
  fi
}

_msdk_has_tsc() {
  command -v tsc >/dev/null 2>&1 || command -v npx >/dev/null 2>&1
}

_msdk_tsc() {
  if command -v tsc >/dev/null 2>&1; then
    tsc --noEmit -p "$1"
  else
    npx -y -p typescript@5.9 tsc --noEmit -p "$1"
  fi
}

# Compiles and executes one C++20 module client test or example source file.
_msdk_compile_and_run_cpp() {
  local cap="$1" src="$2" out_bin="$3"
  local cxx="${CXX:-c++}"
  local flags=(-std=c++20 -Wall -Wextra -Werror)
  local link_flags=()
  case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*) ;;
    Linux)
      flags+=(-fsanitize=address,undefined -fno-sanitize-recover=all -fno-omit-frame-pointer)
      link_flags+=(-fsanitize=address,undefined -ldl -pthread)
      ;;
    Darwin)
      flags+=(-fsanitize=address,undefined -fno-sanitize-recover=all -fno-omit-frame-pointer)
      link_flags+=(-fsanitize=address,undefined)
      ;;
  esac
  local cap_rel
  cap_rel="$(_msdk_cap_dir "$cap")" || return 1
  mkdir -p "$(dirname "$out_bin")"
  # A test that names the module's exports instead of opening its library at run time links it.
  local lib_var="NV_$(printf '%s' "$cap" | tr 'a-z-' 'A-Z_')_DYLIB"
  if [ -n "${!lib_var:-}" ] && ! grep -qE 'dlopen|LoadLibrary' "$src"; then
    link_flags+=("${!lib_var}" "$NV_RUNTIME_LIB" "-Wl,-rpath,$(dirname "$NV_RUNTIME_LIB")")
  fi
  "$cxx" "${flags[@]}" \
    -I"$MODULE_SDK_ROOT/packages/core/host-cxx/include" \
    -I"$MODULE_SDK_ROOT/packages/core/host-cxx/tests/support/include" \
    -I"$MODULE_SDK_ROOT/$cap_rel/cxx/include" \
    -I"$MODULE_SDK_ROOT/cxx/include" \
    "$src" -o "$out_bin" "${link_flags[@]}" || return 1
  "$out_bin" || return 1
}

# Discovers and runs every C++ module client test and `examples/cpp/main.cpp`.
module_sdk_run_cxx() {
  local cap src bin found=0 cap_rel
  local caps=()
  while IFS= read -r cap; do
    [ -n "$cap" ] && caps+=("$cap")
  done < <(_msdk_caps "$@")

  local test_items=() ex_items=()
  for cap in ${caps[@]+"${caps[@]}"}; do
    cap_rel="$(_msdk_cap_dir "$cap")" || continue
    local tdir="$MODULE_SDK_ROOT/$cap_rel/cxx/tests"
    if [ -d "$tdir" ]; then
      while IFS= read -r src; do
        [ -f "$src" ] || continue
        test_items+=("$cap:$src")
        found=1
      done < <(find "$tdir" -maxdepth 1 -type f \( -name 'client.cpp' -o -name 'client_test.cpp' -o -name 'client_*.cpp' -o -name '*_client_test.cpp' \) | LC_ALL=C sort)
    fi
    local ex="$MODULE_SDK_ROOT/$cap_rel/examples/cpp/main.cpp"
    if [ -f "$ex" ]; then
      ex_items+=("$cap:$ex")
      found=1
    fi
  done
  [ "$found" -eq 1 ] || return 0

  _msdk_ensure_spec_bindings ${caps[@]+"${caps[@]}"} || return 1
  _msdk_ensure_live_libs ${caps[@]+"${caps[@]}"} || return 1

  local item stem
  for item in ${test_items[@]+"${test_items[@]}"}; do
    cap="${item%%:*}"
    src="${item#*:}"
    stem="$(basename "$src" .cpp)"
    bin="$BUILD_ROOT/module-cxx/$cap/$stem"
    echo "[module-sdk:cxx] test $cap ($stem)"
    _msdk_run_live _msdk_compile_and_run_cpp "$cap" "$src" "$bin" || return 1
  done

  for item in ${ex_items[@]+"${ex_items[@]}"}; do
    cap="${item%%:*}"
    src="${item#*:}"
    bin="$BUILD_ROOT/module-cxx/$cap/example_cpp"
    echo "[module-sdk:cxx] example $cap"
    _msdk_compile_and_run_cpp "$cap" "$src" "$bin" || return 1
  done
}

# Discovers and runs every Swift module client test and `examples/swift/Package.swift` (Darwin).
module_sdk_run_swift() {
  if [ "$(uname -s)" != "Darwin" ]; then
    echo "note: skipping Apple Swift module client tests/examples on $(uname -s)"
    return 0
  fi
  local cap found=0
  local caps=()
  while IFS= read -r cap; do
    [ -n "$cap" ] && caps+=("$cap")
  done < <(_msdk_caps "$@")

  local test_caps=() ex_caps=() cap_rel
  for cap in ${caps[@]+"${caps[@]}"}; do
    cap_rel="$(_msdk_cap_dir "$cap")" || continue
    local mod="$MODULE_SDK_ROOT/$cap_rel"
    if [ -f "$mod/Package.swift" ] && [ -d "$mod/apple/Tests" ]; then
      if find "$mod/apple/Tests" -maxdepth 2 -type f \( -name 'Client.swift' -o -name '*Client*.swift' \) | grep -q .; then
        test_caps+=("$cap")
        found=1
      fi
    fi
    if [ -f "$mod/examples/swift/Package.swift" ]; then
      ex_caps+=("$cap")
      found=1
    fi
  done
  [ "$found" -eq 1 ] || return 0

  _msdk_ensure_spec_bindings ${caps[@]+"${caps[@]}"} || return 1
  _msdk_ensure_live_libs ${caps[@]+"${caps[@]}"} || return 1

  for cap in ${test_caps[@]+"${test_caps[@]}"}; do
    cap_rel="$(_msdk_cap_dir "$cap")" || return 1
    echo "[module-sdk:swift] test $cap"
    _msdk_run_live swift test \
      --package-path "$MODULE_SDK_ROOT/$cap_rel" \
      --scratch-path "$BUILD_ROOT/module-swift/$cap" \
      -Xswiftc -warnings-as-errors || return 1
  done

  for cap in ${ex_caps[@]+"${ex_caps[@]}"}; do
    cap_rel="$(_msdk_cap_dir "$cap")" || return 1
    echo "[module-sdk:swift] example $cap"
    swift run \
      --package-path "$MODULE_SDK_ROOT/$cap_rel/examples/swift" \
      --scratch-path "$BUILD_ROOT/module-swift-ex/$cap" \
      -Xswiftc -warnings-as-errors || return 1
  done
}

# Detects whether an Android SDK exists locally for Robolectric Gradle tests.
_msdk_has_android_sdk() {
  if [ -n "${ANDROID_HOME:-}" ] && [ -d "$ANDROID_HOME" ]; then return 0; fi
  if [ -n "${ANDROID_SDK_ROOT:-}" ] && [ -d "$ANDROID_SDK_ROOT" ]; then return 0; fi
  local d
  for d in "$HOME/Library/Android/sdk" "$HOME/Android/Sdk" "/usr/local/lib/android/sdk"; do
    [ -d "$d" ] && return 0
  done
  return 1
}

# Resolves `kotlinx-coroutines-core-jvm` JAR (for standalone `kotlinc` module examples using
# `Flow` / `suspendCancellableCoroutine`): checks env override, Gradle/Maven caches, and falls back
# to downloading 1.8.1 into `$BUILD_ROOT/deps`.
_msdk_find_coroutines_jar() {
  if [ -n "${NV_KOTLINX_COROUTINES_JAR:-}" ] && [ -f "$NV_KOTLINX_COROUTINES_JAR" ]; then
    echo "$NV_KOTLINX_COROUTINES_JAR"
    return 0
  fi
  local found=""
  local ver
  for ver in 1.8.1 1.7.3 1.7.1 1.9.0 1.10.1; do
    found="$(find "${GRADLE_USER_HOME:-$HOME/.gradle}/caches/modules-2/files-2.1/org.jetbrains.kotlinx/kotlinx-coroutines-core-jvm/$ver" \
      -maxdepth 3 -name "kotlinx-coroutines-core-jvm-$ver.jar" -print -quit 2>/dev/null || true)"
    if [ -n "$found" ] && [ -f "$found" ]; then
      echo "$found"
      return 0
    fi
  done
  found="$(find "${GRADLE_USER_HOME:-$HOME/.gradle}/caches/modules-2/files-2.1/org.jetbrains.kotlinx/kotlinx-coroutines-core-jvm" \
    "$HOME/.m2/repository/org/jetbrains/kotlinx/kotlinx-coroutines-core-jvm" \
    -name 'kotlinx-coroutines-core-jvm-*.jar' ! -name '*-sources.jar' ! -name '*-javadoc.jar' -print -quit 2>/dev/null || true)"
  if [ -n "$found" ] && [ -f "$found" ]; then
    echo "$found"
    return 0
  fi
  local cached="$BUILD_ROOT/deps/kotlinx-coroutines-core-jvm-1.8.1.jar"
  if [ ! -f "$cached" ]; then
    mkdir -p "$(dirname "$cached")"
    curl -fsSL -o "$cached" \
      "https://repo1.maven.org/maven2/org/jetbrains/kotlinx/kotlinx-coroutines-core-jvm/1.8.1/kotlinx-coroutines-core-jvm-1.8.1.jar" || return 1
  fi
  echo "$cached"
}

# Discovers and runs Kotlin/Android module client tests (one batched Gradle call) and standalone
# desktop JVM Kotlin examples (`packages/modules/<cap>/examples/kotlin/Main.kt`).
module_sdk_run_java() {
  local cap found=0
  local caps=()
  while IFS= read -r cap; do
    [ -n "$cap" ] && caps+=("$cap")
  done < <(_msdk_caps "$@")

  local test_caps=() ex_caps=() cap_rel
  for cap in ${caps[@]+"${caps[@]}"}; do
    cap_rel="$(_msdk_cap_dir "$cap")" || continue
    local mod="$MODULE_SDK_ROOT/$cap_rel"
    if [ -d "$mod/android/src/test/kotlin" ]; then
      if find "$mod/android/src/test/kotlin" -type f -name '*ClientTest.kt' | grep -q .; then
        test_caps+=("$cap")
        found=1
      fi
    fi
    if [ -f "$mod/examples/kotlin/Main.kt" ]; then
      ex_caps+=("$cap")
      found=1
    fi
  done
  [ "$found" -eq 1 ] || return 0

  _msdk_ensure_spec_bindings ${caps[@]+"${caps[@]}"} || return 1

  # 1. Standalone desktop JVM Kotlin examples (`kotlinc` + `java`).
  if [ "${#ex_caps[@]}" -gt 0 ]; then
    if ! command -v kotlinc >/dev/null 2>&1; then
      if [ "${NV_HOST_RUNTIMES_OPTIONAL:-0}" = "1" ]; then
        echo "note: kotlinc not on PATH; skipping Kotlin module examples"
      else
        echo "error: kotlinc is required to compile packages/modules/*/examples/kotlin/Main.kt" >&2
        return 1
      fi
    else
      local host_out="$BUILD_ROOT/host-java"
      if [ ! -d "$host_out/io/github/nativeview/host" ]; then
        local src java_sources=()
        mkdir -p "$host_out"
        while IFS= read -r -d '' src; do java_sources+=("$src"); done \
          < <(find "$MODULE_SDK_ROOT/packages/core/host-java/src/main/java" -name '*.java' -print0)
        javac --release 11 -Xlint:all -Werror -d "$host_out" "${java_sources[@]}" || return 1
      fi
      local coroutines_jar
      coroutines_jar="$(_msdk_find_coroutines_jar)" || return 1
      for cap in "${ex_caps[@]}"; do
        cap_rel="$(_msdk_cap_dir "$cap")" || return 1
        local ex="$MODULE_SDK_ROOT/$cap_rel/examples/kotlin/Main.kt"
        local kt_dir="$MODULE_SDK_ROOT/$cap_rel/android/src/main/kotlin/io/github/nativeview/hybrid"
        local kt_srcs=("$ex")
        local f
        for f in "$kt_dir"/*.generated.kt; do
          [ -f "$f" ] && kt_srcs+=("$f")
        done
        # Generated policy constants the example may import: plain Java, without Android types.
        local policy_out="$BUILD_ROOT/module-kotlin-ex/$cap-policy" policies=()
        mkdir -p "$policy_out"
        while IFS= read -r -d '' f; do policies+=("$f"); done \
          < <(find "$MODULE_SDK_ROOT/$cap_rel/android/src/main/java" -path '*/generated/*Policy.java' -print0 2>/dev/null)
        if [ "${#policies[@]}" -gt 0 ]; then
          javac --release 11 -Xlint:all -Werror -cp "$host_out" -d "$policy_out" "${policies[@]}" || return 1
        fi
        local cp="$host_out:$coroutines_jar:$policy_out"
        local jar="$BUILD_ROOT/module-kotlin-ex/$cap.jar"
        mkdir -p "$(dirname "$jar")"
        local pkg main_cls
        pkg="$(sed -nE 's/^package[[:space:]]+([A-Za-z0-9_.]+).*/\1/p' "$ex" | head -n 1)"
        main_cls="${pkg:+${pkg}.}MainKt"
        echo "[module-sdk:java] example $cap ($main_cls)"
        kotlinc -cp "$cp" -include-runtime -d "$jar" "${kt_srcs[@]}" || return 1
        java -cp "$cp:$jar" "$main_cls" || return 1
      done
    fi
  fi

  # 2. Android Robolectric client tests (single batched Gradle invocation for all discovered caps).
  if [ "${#test_caps[@]}" -gt 0 ]; then
    if _msdk_has_android_sdk && [ -x "$MODULE_SDK_ROOT/scripts/test-android.sh" ]; then
      local tasks=()
      for cap in "${test_caps[@]}"; do
        tasks+=(":nativeview-${cap}-android:testDebugUnitTest")
      done
      _msdk_ensure_live_libs "${test_caps[@]}" || return 1
      _msdk_ensure_android_shell_lib || return 1
      echo "[module-sdk:java] gradle tests: ${tasks[*]}"
      NV_REQUIRE_LIVE_TESTS=1 "$MODULE_SDK_ROOT/scripts/test-android.sh" --no-daemon --console=plain "${tasks[@]}" || return 1
    else
      echo "note: Android SDK unavailable; skipping Robolectric module client tests (${test_caps[*]})"
    fi
  fi
}

# Reads `name:` from a Dart `pubspec.yaml`.
_msdk_dart_pkg_name() {
  sed -nE 's/^name:[[:space:]]*([A-Za-z0-9_]+).*/\1/p' "$1" | head -n 1
}

# Reads sibling `nativeview_<mod>_dart` dependencies from a Dart `pubspec.yaml`.
_msdk_dart_sibling_deps() {
  sed -nE 's/^[[:space:]]*(nativeview_[A-Za-z0-9_]+_dart):.*/\1/p' "$1"
}

# Copies a Dart module directory into `$work/<crate_rel>/dart` (once).
_msdk_dart_stage_mod() {
  local work="$1" cap="$2" cap_rel
  cap_rel="$(_msdk_cap_dir "$cap")" || return 1
  local dst="$work/$cap_rel/dart"
  [ -f "$dst/pubspec.yaml" ] && return 0
  mkdir -p "$dst"
  (cd "$MODULE_SDK_ROOT/$cap_rel/dart" && tar cf - --exclude .dart_tool --exclude pubspec.lock --exclude build .) \
    | (cd "$dst" && tar xf -)
}

# Discovers and runs every pure-Dart web-parity module (`web_parity_entry.dart`), every module
# Dart client test (`*client*_test.dart`), and every Dart example (`examples/dart/main.dart`).
# Expects `$1` to be the Dart workspace staging directory (`$work`, with `packages/core/host-dart`
# already staged inside it; stages it if absent).
module_sdk_run_dart() {
  local work="$1"
  shift
  local cap found=0 cap_rel
  local caps=()
  while IFS= read -r cap; do
    [ -n "$cap" ] && caps+=("$cap")
  done < <(_msdk_caps "$@")

  local parity_caps=() client_caps=() ex_caps=()
  for cap in ${caps[@]+"${caps[@]}"}; do
    cap_rel="$(_msdk_cap_dir "$cap")" || continue
    local ddir="$MODULE_SDK_ROOT/$cap_rel/dart"
    if [ -f "$ddir/test/web_parity_entry.dart" ]; then
      parity_caps+=("$cap")
      found=1
    fi
    if [ -d "$ddir/test" ] && find "$ddir/test" -maxdepth 2 -type f -name '*client*_test.dart' | grep -q .; then
      client_caps+=("$cap")
      found=1
    fi
    if [ -f "$MODULE_SDK_ROOT/$cap_rel/examples/dart/main.dart" ]; then
      ex_caps+=("$cap")
      found=1
    fi
  done
  [ "$found" -eq 1 ] || return 0

  _msdk_ensure_spec_bindings ${caps[@]+"${caps[@]}"} || return 1

  # Ensure host-dart is staged in `$work`.
  local host="$work/packages/core/host-dart"
  if [ ! -f "$host/pubspec.yaml" ]; then
    mkdir -p "$host"
    (cd "$MODULE_SDK_ROOT/packages/core/host-dart" && tar cf - --exclude .dart_tool --exclude pubspec.lock --exclude build .) \
      | (cd "$host" && tar xf -)
  fi

  # 1. Pure-Dart web-parity modules (VM + dart2js on node, offline zero pub.dev deps).
  for cap in ${parity_caps[@]+"${parity_caps[@]}"}; do
    _msdk_dart_stage_mod "$work" "$cap"
    local mod_dir="$work/packages/modules/$cap/dart"
    local pkg dep dep_cap extra_pkgs=""
    pkg="$(_msdk_dart_pkg_name "$mod_dir/pubspec.yaml")"
    while IFS= read -r dep; do
      [ -n "$dep" ] || continue
      [ "$dep" = "$pkg" ] && continue
      dep_cap="${dep#nativeview_}"
      dep_cap="${dep_cap%_dart}"
      dep_cap="${dep_cap//_/-}"
      if [ -d "$MODULE_SDK_ROOT/packages/modules/$dep_cap/dart" ]; then
        _msdk_dart_stage_mod "$work" "$dep_cap"
        extra_pkgs="${extra_pkgs},
    { \"name\": \"$dep\", \"rootUri\": \"../../../$dep_cap/dart/\", \"packageUri\": \"lib/\", \"languageVersion\": \"3.6\" }"
      fi
    done < <(_msdk_dart_sibling_deps "$mod_dir/pubspec.yaml")
    mkdir -p "$mod_dir/.dart_tool"
    cat >"$mod_dir/.dart_tool/package_config.json" <<EOF
{
  "configVersion": 2,
  "packages": [
    { "name": "$pkg", "rootUri": "../", "packageUri": "lib/", "languageVersion": "3.6" },
    { "name": "nativeview_host", "rootUri": "../../../../core/host-dart/", "packageUri": "lib/", "languageVersion": "3.6" }${extra_pkgs}
  ]
}
EOF
    echo "[module-sdk:dart] web-parity $cap"
    (
      cd "$mod_dir" &&
      dart run --packages=.dart_tool/package_config.json --enable-asserts test/web_parity_entry.dart --vm &&
      dart compile js --packages=.dart_tool/package_config.json -O2 -o "$BUILD_ROOT/${pkg}-web.js" test/web_parity_entry.dart &&
      node "$BUILD_ROOT/${pkg}-web.js"
    ) || return 1
  done

  # 2. Module Dart client tests + examples (resolved in one isolated workspace pub get).
  if [ "${#client_caps[@]}" -gt 0 ] || [ "${#ex_caps[@]}" -gt 0 ]; then
    _msdk_ensure_live_libs ${client_caps[@]+"${client_caps[@]}"} ${ex_caps[@]+"${ex_caps[@]}"} || return 1
    local ws_caps=() seen=" " dep dep_cap
    _msdk_dart_add_ws_cap() {
      local c="$1" c_rel
      case "$seen" in
        *" $c "*) return 0 ;;
      esac
      c_rel="$(_msdk_cap_dir "$c")" || return 0
      [ -f "$MODULE_SDK_ROOT/$c_rel/dart/pubspec.yaml" ] || return 0
      seen="$seen$c "
      _msdk_dart_stage_mod "$work" "$c"
      ws_caps+=("$c")
      local d dc
      while IFS= read -r d; do
        [ -n "$d" ] || continue
        dc="${d#nativeview_}"
        dc="${dc%_dart}"
        dc="${dc//_/-}"
        _msdk_dart_add_ws_cap "$dc"
      done < <(_msdk_dart_sibling_deps "$MODULE_SDK_ROOT/$c_rel/dart/pubspec.yaml")
    }
    for cap in ${client_caps[@]+"${client_caps[@]}"} ${ex_caps[@]+"${ex_caps[@]}"}; do
      _msdk_dart_add_ws_cap "$cap"
    done
    local ws_yaml="$work/pubspec.yaml"
    {
      echo "name: _nativeview_host_dart_test_ws"
      echo "publish_to: none"
      echo "environment:"
      echo "  sdk: ^3.6.0"
      echo "workspace:"
      echo "  - packages/core/host-dart"
      for cap in ${ws_caps[@]+"${ws_caps[@]}"}; do
        cap_rel="$(_msdk_cap_dir "$cap")" || continue
        echo "  - $cap_rel/dart"
      done
    } >"$ws_yaml"
    (cd "$work" && (dart pub get --offline || dart pub get) >/dev/null) || return 1

    for cap in ${client_caps[@]+"${client_caps[@]}"}; do
      cap_rel="$(_msdk_cap_dir "$cap")" || return 1
      local mod_dir="$work/$cap_rel/dart"
      echo "[module-sdk:dart] client test $cap"
      (
        cd "$mod_dir" &&
        dart analyze --fatal-infos &&
        NV_REPO_ROOT="$MODULE_SDK_ROOT" dart test --run-skipped
      ) || return 1
    done

    for cap in ${ex_caps[@]+"${ex_caps[@]}"}; do
      cap_rel="$(_msdk_cap_dir "$cap")" || return 1
      local ex="$MODULE_SDK_ROOT/$cap_rel/examples/dart/main.dart"
      echo "[module-sdk:dart] example $cap"
      dart run --enable-asserts --packages="$work/.dart_tool/package_config.json" "$ex" || return 1
    done
  fi
}

# Discovers and runs every TypeScript module test (`{js,ts}/test/*.test.ts`) and every
# TypeScript example (`examples/typescript/main.ts`), including `tsc --noEmit`.
module_sdk_run_ts() {
  local host_ts="$MODULE_SDK_ROOT/packages/core/host-ts"
  local cap found=0 cap_rel
  local caps=()
  while IFS= read -r cap; do
    [ -n "$cap" ] && caps+=("$cap")
  done < <(_msdk_caps "$@")

  local ts_caps=()
  for cap in ${caps[@]+"${caps[@]}"}; do
    cap_rel="$(_msdk_cap_dir "$cap")" || continue
    local has_ts=0
    for sub in js ts; do
      local cand="$MODULE_SDK_ROOT/$cap_rel/$sub"
      if [ -d "$cand/test" ] && find "$cand/test" -maxdepth 1 -type f -name '*.test.ts' | grep -q .; then
        has_ts=1
      fi
    done
    if [ -f "$MODULE_SDK_ROOT/$cap_rel/examples/typescript/main.ts" ]; then
      has_ts=1
    fi
    if [ "$has_ts" -eq 1 ]; then
      ts_caps+=("$cap")
      found=1
    fi
  done
  [ "$found" -eq 1 ] || return 0

  _msdk_ensure_spec_bindings ${ts_caps[@]+"${ts_caps[@]}"} || return 1

  for cap in ${ts_caps[@]+"${ts_caps[@]}"}; do
    cap_rel="$(_msdk_cap_dir "$cap")" || continue
    for sub in js ts; do
      local cand="$MODULE_SDK_ROOT/$cap_rel/$sub"
      if [ -d "$cand/test" ] && find "$cand/test" -maxdepth 1 -type f -name '*.test.ts' | grep -q .; then
        echo "[module-sdk:ts] test $cap ($sub)"
        node --import "$host_ts/test/resolve_source.mjs" --test "$cand"/test/*.test.ts || return 1
        if [ -f "$cand/tsconfig.json" ]; then
          _msdk_tsc "$cand/tsconfig.json" || return 1
        fi
      fi
    done

    local ex="$MODULE_SDK_ROOT/$cap_rel/examples/typescript/main.ts"
    if [ -f "$ex" ]; then
      echo "[module-sdk:ts] example $cap"
      node --import "$host_ts/test/resolve_source.mjs" "$ex" || return 1
      # Typecheck the standalone example against the module's tsconfig + host-ts sources.
      local ex_cfg_dir="$BUILD_ROOT/module-ts-ex/$cap"
      mkdir -p "$ex_cfg_dir"
      cat >"$ex_cfg_dir/tsconfig.json" <<EOF
{
  "compilerOptions": {
    "target": "ES2022",
    "module": "ESNext",
    "moduleResolution": "Bundler",
    "lib": ["ES2024", "DOM"],
    "types": [],
    "strict": true,
    "allowJs": true,
    "checkJs": true,
    "noEmit": true,
    "allowImportingTsExtensions": true,
    "verbatimModuleSyntax": true,
    "erasableSyntaxOnly": true,
    "isolatedModules": true,
    "skipLibCheck": true,
    "paths": {
      "@nativeview/host": [
        "$host_ts/src/index.ts"
      ]
    }
  },
  "files": [
    "$host_ts/test/node.d.ts",
    "$ex"
  ]
}
EOF
      _msdk_tsc "$ex_cfg_dir/tsconfig.json" || return 1
    fi
  done
  [ "$found" -eq 1 ] || return 0
}
