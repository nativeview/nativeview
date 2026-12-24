# shellcheck shell=bash
# Apple (macOS AppKit, iOS Simulator, SwiftUI) suite definitions for `scripts/check-all.sh`.

suite_macos_appkit() {
  local build_dir="$BUILD_ROOT/macos-shell"
  cmake_build_host hosts/macos-shell macos-shell
  build_host_cdylibs
  if otool -L "$build_dir/nv_macos_shell" | grep -E 'WebKit|AVFoundation|CoreMedia'; then
    echo "error: default nv_macos_shell unexpectedly linked optional module frameworks" >&2
    return 1
  fi
  if [ ! -f "$KITCHEN_SINK_DYLIB" ]; then
    echo "error: expected kitchen-sink dylib at $KITCHEN_SINK_DYLIB" >&2
    return 1
  fi
  if [ ! -f "$STUDIO_DYLIB" ]; then
    echo "error: expected studio dylib at $STUDIO_DYLIB" >&2
    return 1
  fi
  NV_TEST_KITCHEN_SINK_DYLIB="$KITCHEN_SINK_DYLIB" \
    NV_TEST_STUDIO_DYLIB="$STUDIO_DYLIB" \
    attempt ctest --test-dir "$build_dir" --output-on-failure

  local paint_dir="$BUILD_ROOT/macos-shell-paint-modules"
  cmake_configure hosts/macos-shell "$paint_dir" ${CMAKE_GEN_ARGS[@]+"${CMAKE_GEN_ARGS[@]}"} -DNV_SKIP_CODEGEN=ON \
    -DNV_MODULES="svg;canvas;image;text-input;toggle;gauge;progress;date-text;charts" || return 1
  cmake --build "$paint_dir" --target nv_macos_shell nv_macos_paint_components_test || return 1
  attempt ctest --test-dir "$paint_dir" -R macos_paint_components_test --no-tests=error --output-on-failure

  local empty_dir="$BUILD_ROOT/macos-shell-empty"
  cmake_configure hosts/macos-shell "$empty_dir" ${CMAKE_GEN_ARGS[@]+"${CMAKE_GEN_ARGS[@]}"} -DNV_SKIP_CODEGEN=ON -DNV_MODULES="" || return 1
  cmake --build "$empty_dir" --target nv_macos_shell || return 1
  if otool -L "$empty_dir/nv_macos_shell" | grep -E 'WebKit|AVFoundation|CoreMedia'; then
    echo "error: empty nv_macos_shell unexpectedly linked optional module frameworks" >&2
    return 1
  fi
  if nm -U "$empty_dir/nv_macos_shell" | grep -E 'NvAppleTextInput|NvInputTextField|NvSecureInputTextField|make_text_input_view_component|text_input5apple'; then
    echo "error: empty nv_macos_shell unexpectedly linked text-input module symbols" >&2
    return 1
  fi
}

# Steps chain with `&&`: errexit is off when a caller is a condition.
suite_ios_simulator_sdk() {
  cd "$REPO_ROOT" || return 1
  local sdkroot target_root rt_lib
  sdkroot="$(xcrun --sdk iphonesimulator --show-sdk-path)" || return 1
  target_root="${CARGO_TARGET_ROOT:-${CARGO_TARGET_DIR:-$REPO_ROOT/target}}"
  rt_lib="$target_root/aarch64-apple-ios-sim/debug/libnv_runtime.a"
  local rt_cmake_args=()
  local can_link=0
  if has_ios_sim_target; then
    SDKROOT="$sdkroot" IPHONEOS_DEPLOYMENT_TARGET=17.0 \
      cargo rustc --locked -p nativeview-runtime --lib --crate-type staticlib --target aarch64-apple-ios-sim || return 1
    rt_cmake_args=("-DNV_RUNTIME_PREBUILT_LIB=$rt_lib")
    can_link=1
  else
    rt_cmake_args=("-DNV_RUNTIME_SKIP_CARGO=ON")
  fi

  local base_dir="$BUILD_ROOT/ios-shell-base"
  local all_dir="$BUILD_ROOT/ios-shell-all"
  local common_cmake=(
    ${CMAKE_GEN_ARGS[@]+"${CMAKE_GEN_ARGS[@]}"}
    -DCMAKE_SYSTEM_NAME=iOS
    -DCMAKE_OSX_SYSROOT=iphonesimulator
    -DCMAKE_OSX_ARCHITECTURES=arm64
    -DCMAKE_OSX_DEPLOYMENT_TARGET=17.0
    -DCMAKE_BUILD_TYPE=Debug
    -DNV_SKIP_CODEGEN=ON
    -DNV_HOST_SANITIZE=OFF
    ${rt_cmake_args[@]+"${rt_cmake_args[@]}"}
  )

  # 1. Default iOS Simulator host (`-DNV_MODULES=""`): proves zero optional module coupling.
  # ImageIO belongs to the backend itself: it writes the screenshots (`OffscreenCapture`).
  cmake_configure hosts/ios-shell "$base_dir" "${common_cmake[@]}" -DNV_MODULES="" || return 1
  if [ "$can_link" -eq 1 ]; then
    cmake --build "$base_dir" --target nv_ios_shell --parallel || return 1
    if otool -L "$base_dir/nv_ios_shell" | grep -E 'WebKit|AVFoundation|CoreMedia'; then
      echo "error: default nv_ios_shell unexpectedly linked optional module frameworks" >&2
      return 1
    fi
    if nm -U "$base_dir/nv_ios_shell" | grep -E 'NvAppleTextInput|NvIosTextField|NvIosTextView|make_text_input_view_component|text_input5apple'; then
      echo "error: default nv_ios_shell unexpectedly linked text-input module symbols" >&2
      return 1
    fi
  else
    cmake --build "$base_dir" --target nv_backend_apple --parallel || return 1
  fi

  # 2. Full iOS Simulator host (`-DNV_MODULES="svg;canvas;image;text-input;toggle;gauge;progress;date-text;charts;camera;glass;video;webview;native-component"`).
  cmake_configure hosts/ios-shell "$all_dir" "${common_cmake[@]}" -DNV_ENABLE_E2E_PROBE=ON -DNV_MODULES="svg;canvas;image;text-input;toggle;gauge;progress;date-text;charts;camera;glass;video;webview;native-component" || return 1
  if [ "$can_link" -eq 1 ]; then
    cmake --build "$all_dir" --target nv_ios_shell --parallel || return 1
    otool -L "$all_dir/nv_ios_shell" | grep -q 'AVFoundation' || {
      echo "error: full nv_ios_shell missing AVFoundation" >&2
      return 1
    }
    otool -L "$all_dir/nv_ios_shell" | grep -q 'WebKit' || {
      echo "error: full nv_ios_shell missing WebKit" >&2
      return 1
    }
    otool -L "$all_dir/nv_ios_shell" | grep -q 'ImageIO' || {
      echo "error: full nv_ios_shell missing ImageIO" >&2
      return 1
    }
  else
    cmake --build "$all_dir" --target nv_backend_apple nv_svg_apple nv_canvas_apple nv_image_apple nv_text_input_apple nv_toggle_apple nv_gauge_apple nv_progress_apple nv_date_text_apple nv_charts_apple nv_glass_apple nv_video_view_apple nv_webview_view_apple nv_camera_apple nv_native_component_apple --parallel || return 1
  fi

  # 3. visionOS Simulator syntax check on UIKit app-scene core (when xrsimulator SDK is installed).
  if xcrun --sdk xrsimulator --show-sdk-path >/dev/null 2>&1; then
    xcrun --sdk xrsimulator clang \
      -std=c11 -fobjc-arc -Wall -Wextra -Werror -fsyntax-only \
      -Ipackages/modules/app-scene/apple/Sources/NativeViewAppSceneUiKitCore/include \
      packages/modules/app-scene/apple/Sources/NativeViewAppSceneUiKitCore/core.m \
      packages/modules/app-scene/apple/Sources/NativeViewAppSceneUiKitCore/present.m || return 1
  fi

  # 4. UIKit app-scene host unit test on macOS.
  local uikit_test_bin
  uikit_test_bin="$(mktemp -t nv_uikit_host_test_XXXXXX)"
  xcrun --sdk macosx clang++ -std=c++20 -fobjc-arc -Wall -Wextra -Werror \
    -DNV_APP_SCENE_UIKIT_HOST_TEST=1 \
    -Ipackages/core/host-cxx/include \
    -Ipackages/modules/app-scene/cxx/include \
    -Ipackages/modules/app-scene/apple/include \
    -Ipackages/modules/app-scene/apple/Sources/NativeViewAppSceneUiKitCore/include \
    packages/modules/app-scene/apple/UiKit.mm \
    packages/modules/app-scene/apple/Tests/uikit_host.mm \
    -o "$uikit_test_bin" &&
  "$uikit_test_bin" &&
  rm -f "$uikit_test_bin"
}

suite_ios_simulator_e2e() {
  cd "$REPO_ROOT" || return 1
  local bin="$BUILD_ROOT/ios-shell-all/nv_ios_shell"
  if [ ! -x "$bin" ]; then
    echo "error: expected built E2E nv_ios_shell at $bin (run suite_ios_simulator_sdk first)" >&2
    return 1
  fi
  bash "$REPO_ROOT/hosts/ios-shell/e2e/run.sh" "$bin"
}

# The live runtime tests (`NvLiveRuntimeTests`) need libnv_runtime + the host fixture app.
suite_swiftui_kit() {
  host_runtime_ffi_libs || return 1
  local mod
  attempt swift_test packages/backends/apple backend-apple
  attempt swift_test packages/backends/watchos backend-watchos
  for mod in media-fit svg canvas image text-input toggle gauge progress date-text charts glass lottie particles; do
    attempt swift_test "packages/modules/$mod" "${mod}-apple"
  done
  attempt swift_test packages/packs/standard-swift pack-standard-swift
}

# Tests the Swift package `$1` in `$BUILD_ROOT/$2`, warnings as errors.
swift_test() {
  swift test --package-path "$REPO_ROOT/$1" --scratch-path "$BUILD_ROOT/$2" -Xswiftc -warnings-as-errors
}
