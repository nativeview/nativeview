cmake_minimum_required(VERSION 3.24)
project(nv_macos_shell LANGUAGES C CXX OBJC OBJCXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_OBJC_STANDARD 11)
set(CMAKE_OBJC_STANDARD_REQUIRED ON)
set(CMAKE_OBJCXX_STANDARD 20)
set(CMAKE_OBJCXX_STANDARD_REQUIRED ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

set(NV_MODULES "svg;canvas;gpu-canvas;shader;image;glass;lottie;particles;text-input;button;toggle;progress;checkbox;slider;select;date-picker;time-picker;stepper;segmented-control;color-picker;context-menu;notifications;share;splash;web-auth" CACHE STRING "Semicolon-separated optional NV modules to link into host shells (e.g. svg;canvas;gpu-canvas;shader;image;glass;lottie;particles;text-input;button;toggle;progress;checkbox;slider;select;date-picker;time-picker;stepper;segmented-control;color-picker;context-menu;notifications;share;splash;web-auth;camera;video;webview)")

option(NV_ENABLE_COMPANION "Build macOS shell in Native View Companion mode" OFF)
set(NV_STATIC_APP_LIB "" CACHE FILEPATH "Optional static app archive linked directly into nv_macos_shell")
if(NV_ENABLE_COMPANION)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/framework/companion/apple/Setup.cmake")
endif()

# `nv::host_cxx` + `nv::runtime`.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NvHostStack.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NvOsModules.cmake")
nv_add_apple_os_modules()

set(NV_APPLE_BACKEND_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/backends/apple")
set(NV_MODULES_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules")

add_subdirectory("${NV_APPLE_BACKEND_DIR}" "${CMAKE_BINARY_DIR}/nv_backend_apple")

# Optional Apple module adapters (always configured as static targets for testing via
# `NvOsModules.cmake`, but NEVER linked into `nv::backend_apple` or the default
# `nv_macos_shell` executable unless opted in via `-DNV_MODULES=...`).
nv_add_apple_optional_modules()

add_executable(nv_macos_shell
  main.mm
  Modules.mm
  RCTNvMacComponentView.mm
  Screenshot.mm
)
target_include_directories(nv_macos_shell PRIVATE
  "${CMAKE_CURRENT_SOURCE_DIR}/include")
target_compile_options(nv_macos_shell PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_macos_shell PRIVATE
  nv::backend_apple
  ${NV_APPLE_OS_MODULE_TARGETS}
)
target_link_options(nv_macos_shell PRIVATE
  $<$<OR:$<CONFIG:Release>,$<CONFIG:MinSizeRel>>:-Wl,-dead_strip>
)
nv_configure_host_modules(TARGET nv_macos_shell HOST macos SCOPE PRIVATE)
option(NV_ENABLE_OTA_GUEST "Link nativeview-guest-wasm OTA guest runner when updater is enabled" ON)
nv_module_enabled(_nv_has_updater updater)
if(_nv_has_updater AND TARGET nv_updater_cabi)
  target_compile_definitions(nv_macos_shell PRIVATE NV_HAS_UPDATER=1)
  target_link_libraries(nv_macos_shell PRIVATE nv::updater_cabi)
  get_target_property(_nv_upd_type nv_updater_cabi TYPE)
  if(_nv_upd_type STREQUAL "SHARED_LIBRARY")
    add_custom_command(TARGET nv_macos_shell POST_BUILD
      COMMAND "${CMAKE_COMMAND}" -E copy_if_different
        "$<TARGET_FILE:nv::updater_cabi>"
        "$<TARGET_FILE_DIR:nv_macos_shell>"
      COMMENT "Staging libnativeview_updater alongside nv_macos_shell")
  endif()
  set(_nv_ota_guest_cmake "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/framework/guest-wasm/cxx/NvOtaGuest.cmake")
  if(NV_ENABLE_OTA_GUEST AND EXISTS "${_nv_ota_guest_cmake}")
    include("${_nv_ota_guest_cmake}")
    if(TARGET nv_ota_guest_cabi)
      target_compile_definitions(nv_macos_shell PRIVATE NV_HAS_OTA_GUEST=1)
      target_link_libraries(nv_macos_shell PRIVATE nv::ota_guest_cabi)
      get_target_property(_nv_ota_type nv_ota_guest_cabi TYPE)
      if(_nv_ota_type STREQUAL "SHARED_LIBRARY")
        add_custom_command(TARGET nv_macos_shell POST_BUILD
          COMMAND "${CMAKE_COMMAND}" -E copy_if_different
            "$<TARGET_FILE:nv::ota_guest_cabi>"
            "$<TARGET_FILE_DIR:nv_macos_shell>"
          COMMENT "Staging libnativeview_guest_wasm alongside nv_macos_shell")
      endif()
    endif()
  endif()
endif()
if(NV_STATIC_APP_LIB)
  if(NOT EXISTS "${NV_STATIC_APP_LIB}")
    message(FATAL_ERROR "nv_macos_shell: NV_STATIC_APP_LIB does not exist: '${NV_STATIC_APP_LIB}'")
  endif()
  target_link_libraries(nv_macos_shell PRIVATE "${NV_STATIC_APP_LIB}")
  target_compile_definitions(nv_macos_shell PRIVATE NV_STATIC_APP_LINKED=1)
endif()
if(NV_STATIC_APP_LIB OR NV_STATIC_APP)
  target_link_options(nv_macos_shell PRIVATE -Wl,-u,_nv_get_interface)
endif()
if(NV_ENABLE_COMPANION)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/framework/companion/apple" "${CMAKE_BINARY_DIR}/nv_companion_apple")
  target_compile_definitions(nv_macos_shell PRIVATE NV_ENABLE_COMPANION=1)
  target_link_libraries(nv_macos_shell PRIVATE nv::companion_apple)
endif()

enable_testing()

# Test-only static helper sharing `RCTNvMacComponentView` across CTest binaries.
add_library(nv_test_macos_shell STATIC
  RCTNvMacComponentView.mm
)
target_include_directories(nv_test_macos_shell PUBLIC
  "${CMAKE_CURRENT_SOURCE_DIR}/include"
  "${CMAKE_CURRENT_SOURCE_DIR}/tests/include")
target_compile_options(nv_test_macos_shell PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_test_macos_shell PUBLIC
  nv::backend_apple
)

foreach(_fixture NO_ENTRY NO_SURFACE STATEFUL CREATE_FAIL)
  string(TOLOWER "${_fixture}" _name)
  add_library(nv_test_dylib_${_name} SHARED tests/dylib_fixtures.cpp)
  target_compile_definitions(nv_test_dylib_${_name} PRIVATE NV_FIXTURE_${_fixture}=1)
  target_include_directories(nv_test_dylib_${_name} PRIVATE
    "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/core/host-cxx/include" "${NV_APPLE_BACKEND_DIR}/include")
  target_compile_options(nv_test_dylib_${_name} PRIVATE -Wall -Wextra -Werror)
  add_dependencies(nv_test_dylib_${_name} nv_runtime)  # generated headers
endforeach()

add_executable(nv_macos_shell_test
  tests/basic.mm
  tests/basic_scene.mm
  tests/basic_runtime_a11y.mm
)
target_compile_options(nv_macos_shell_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_compile_definitions(nv_macos_shell_test PRIVATE
  NV_TEST_NO_ENTRY_DYLIB="$<TARGET_FILE:nv_test_dylib_no_entry>"
  NV_TEST_NO_SURFACE_DYLIB="$<TARGET_FILE:nv_test_dylib_no_surface>"
  NV_TEST_STATEFUL_DYLIB="$<TARGET_FILE:nv_test_dylib_stateful>"
  NV_TEST_CREATE_FAIL_DYLIB="$<TARGET_FILE:nv_test_dylib_create_fail>"
)
target_link_libraries(nv_macos_shell_test PRIVATE nv_test_macos_shell nv::svg_apple nv::image_apple nv::text_input_apple)
add_dependencies(nv_macos_shell_test
  nv_test_dylib_no_entry nv_test_dylib_no_surface nv_test_dylib_stateful nv_test_dylib_create_fail)
add_test(NAME macos_shell_test COMMAND nv_macos_shell_test)

foreach(_entry
  parity:rendering/parity
  canvas_parity:rendering/canvas_parity
  hit_test:input/hit_test
  svg:rendering/svg
  paint_components:rendering/paint_components
  top_layer:rendering/top_layer
  raw_pointer:input/raw_pointer
  scroll_snap:input/scroll_snap
  scroll_prepare:input/scroll_prepare
  scroll_viewport:input/scroll_viewport
  external_drag:input/external_drag
  text_fit:rendering/text_fit
  text_selection:rendering/text_selection
  text_selection_edge:rendering/text_selection_edge
  text_selection_matrix:rendering/text_selection_matrix
  text_decoration:rendering/text_decoration
  shortcuts:input/shortcuts
  press_focus:input/press_focus
  native_popover:input/native_popover
  appearance:platform/appearance
  frame0_cache:platform/frame0_cache
  markdown_editor:platform/markdown_editor
  motion_card:platform/motion_card
  rolling_balance:platform/rolling_balance
  context_menu_scrub:platform/context_menu_scrub
  glass:rendering/glass
  lottie:rendering/lottie
  particles:rendering/particles
  conformance:conformance
  pack_conformance:pack_conformance
)
  string(REPLACE ":" ";" _parts "${_entry}")
  list(GET _parts 0 _suite)
  list(GET _parts 1 _src)
  add_executable(nv_macos_${_suite}_test tests/${_src}.mm)
  target_compile_options(nv_macos_${_suite}_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
  target_link_libraries(nv_macos_${_suite}_test PRIVATE nv_test_macos_shell)
  add_test(NAME macos_${_suite}_test COMMAND nv_macos_${_suite}_test)
  nv_host_sanitize(nv_macos_${_suite}_test)  # every suite of this loop, so a new one cannot miss it
endforeach()
target_link_libraries(nv_macos_conformance_test PRIVATE nv::host_test_support)
target_compile_definitions(nv_macos_appearance_test PRIVATE
  NV_TEST_STATEFUL_DYLIB="$<TARGET_FILE:nv_test_dylib_stateful>")
add_dependencies(nv_macos_appearance_test nv_test_dylib_stateful)
target_link_libraries(nv_macos_frame0_cache_test PRIVATE nv::host_test_support)
target_compile_definitions(nv_macos_frame0_cache_test PRIVATE
  NV_TEST_DIRECT_FFI_DYLIB="$<TARGET_FILE:nv_test_dylib_direct_ffi>")
add_dependencies(nv_macos_frame0_cache_test nv_test_dylib_direct_ffi)
target_link_libraries(nv_macos_pack_conformance_test PRIVATE nv::host_test_support)
nv_configure_host_modules(TARGET nv_macos_pack_conformance_test HOST macos SCOPE PRIVATE EXPLICIT_MODULES MODULES "canvas;svg;shader;gauge;charts")
target_link_libraries(nv_macos_parity_test PRIVATE nv::canvas_apple nv::canvas_cxx)
target_link_libraries(nv_macos_canvas_parity_test PRIVATE nv::canvas_apple nv::canvas_cxx)
target_link_libraries(nv_macos_svg_test PRIVATE nv::svg_apple nv::svg_cxx_fixture)
target_link_libraries(nv_macos_top_layer_test PRIVATE nv::text_input_apple)
target_link_libraries(nv_macos_shortcuts_test PRIVATE nv::text_input_apple)
target_link_libraries(nv_macos_press_focus_test PRIVATE nv::text_input_apple nv::toggle_apple nv::host_test_support)
target_link_libraries(nv_macos_markdown_editor_test PRIVATE nv::text_input_apple nv::svg_apple nv::image_apple)
target_link_libraries(nv_macos_motion_card_test PRIVATE nv::text_input_apple nv::svg_apple nv::image_apple "-framework QuartzCore")
target_link_libraries(nv_macos_rolling_balance_test PRIVATE nv::text_input_apple nv::svg_apple nv::image_apple "-framework QuartzCore")
target_link_libraries(nv_macos_context_menu_scrub_test PRIVATE
  nv::context_menu_apple nv::text_input_apple nv::svg_apple nv::image_apple)
target_link_libraries(nv_macos_glass_test PRIVATE nv::glass_apple)
target_link_libraries(nv_macos_lottie_test PRIVATE nv::lottie_apple)
target_link_libraries(nv_macos_particles_test PRIVATE nv::particles_apple)
target_sources(nv_macos_text_fit_test PRIVATE tests/rendering/text_lifecycle.mm)
target_link_libraries(nv_macos_text_fit_test PRIVATE nv::text_input_apple)
target_link_libraries(nv_macos_text_selection_test PRIVATE nv::host_test_support)
target_link_libraries(nv_macos_text_selection_edge_test PRIVATE nv::host_test_support)
target_link_libraries(nv_macos_text_selection_matrix_test PRIVATE nv::host_test_support)
target_link_libraries(nv_macos_paint_components_test PRIVATE
  nv::gauge_apple nv::date_text_apple nv::charts_apple nv::shader_apple)

add_executable(nv_macos_screenshot_hot_reload_test
  tests/screenshot_hot_reload.mm
  Screenshot.mm
  Modules.mm
)
target_include_directories(nv_macos_screenshot_hot_reload_test PRIVATE
  "${CMAKE_CURRENT_SOURCE_DIR}")
target_compile_options(nv_macos_screenshot_hot_reload_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_compile_definitions(nv_macos_screenshot_hot_reload_test PRIVATE
  NV_TEST_NO_SURFACE_DYLIB="$<TARGET_FILE:nv_test_dylib_no_surface>"
  NV_TEST_STATEFUL_DYLIB="$<TARGET_FILE:nv_test_dylib_stateful>"
)
target_link_libraries(nv_macos_screenshot_hot_reload_test PRIVATE
  nv_test_macos_shell
  nv::host_test_support
  ${NV_APPLE_OS_MODULE_TARGETS}
  "-framework IOSurface"
)
nv_configure_host_modules(TARGET nv_macos_screenshot_hot_reload_test HOST macos SCOPE PRIVATE EXPLICIT_MODULES MODULES "")
add_dependencies(nv_macos_screenshot_hot_reload_test nv_test_dylib_no_surface nv_test_dylib_stateful)
add_test(NAME macos_screenshot_hot_reload_test COMMAND nv_macos_screenshot_hot_reload_test)

add_executable(nv_macos_window_manager_test tests/platform/window_manager.mm)
target_compile_options(nv_macos_window_manager_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_macos_window_manager_test PRIVATE nv_test_macos_shell)
add_test(NAME macos_window_manager_test COMMAND nv_macos_window_manager_test)

add_executable(nv_macos_native_views_test tests/platform/native_views.mm)
target_compile_options(nv_macos_native_views_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_macos_native_views_test PRIVATE
  nv_test_macos_shell
  nv::glass_apple
  nv::video_view_apple
  nv::webview_view_apple
  nv::camera_apple
)
add_test(NAME macos_native_views_test COMMAND nv_macos_native_views_test)

add_executable(nv_macos_native_controls_test tests/platform/native_controls.mm)
target_compile_options(nv_macos_native_controls_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_macos_native_controls_test PRIVATE
  nv_test_macos_shell
  nv::svg_apple
  nv::image_apple
  nv::text_input_apple
  nv::button_apple
  nv::toggle_apple
  nv::progress_apple
  nv::checkbox_apple
  nv::slider_apple
  nv::select_apple
  nv::date_picker_apple
  nv::time_picker_apple
  nv::stepper_apple
  nv::segmented_control_apple
  nv::color_picker_apple
)
add_test(NAME macos_native_controls_test COMMAND nv_macos_native_controls_test)
# These need the kitchen-sink app; without it CTest reports them as skipped, not as passed.
set_tests_properties(
  macos_markdown_editor_test
  macos_motion_card_test
  macos_rolling_balance_test
  macos_context_menu_scrub_test
  macos_native_controls_test
  PROPERTIES SKIP_REGULAR_EXPRESSION "SKIP: NV_TEST_KITCHEN_SINK_DYLIB unset")
# Serialize tests that read/write macOS's process-global generalPasteboard.
set_tests_properties(
  macos_text_selection_test
  macos_text_selection_matrix_test
  PROPERTIES RESOURCE_LOCK macos_pasteboard)
# `popUpMenuPositioningItem:` runs a live AppKit menu-tracking loop canceled if a parallel test
# activates or orders a window to front.
set_tests_properties(macos_context_menu_scrub_test PROPERTIES RUN_SERIAL TRUE)

add_executable(nv_apple_mobile_hints_insets_test tests/platform/mobile_hints_insets.mm)
target_compile_options(nv_apple_mobile_hints_insets_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_apple_mobile_hints_insets_test PRIVATE nv_test_macos_shell)
add_test(NAME apple_mobile_hints_insets_test COMMAND nv_apple_mobile_hints_insets_test)

# Compile the `dlopen`'d test fixture with `OBJCXX` so it always uses the exact same compiler and
# ASan runtime as `nv_macos_os_modules_test` even when `CMAKE_CXX_COMPILER` (AppleClang) differs
# from `CMAKE_OBJCXX_COMPILER` (Homebrew LLVM).
set_source_files_properties(tests/direct_ffi_app.cpp PROPERTIES LANGUAGE OBJCXX)
add_library(nv_test_dylib_direct_ffi SHARED tests/direct_ffi_app.cpp)
set_target_properties(nv_test_dylib_direct_ffi PROPERTIES LINKER_LANGUAGE OBJCXX)
target_compile_options(nv_test_dylib_direct_ffi PRIVATE -Wall -Wextra -Werror -fvisibility=hidden -fvisibility-inlines-hidden)
target_link_libraries(nv_test_dylib_direct_ffi PRIVATE
  nv::clipboard_cxx
  nv::filesystem_cxx
  nv::secure_store_cxx
  nv::linking_cxx
  nv::system_env_cxx
  nv::haptics_cxx
)
add_dependencies(nv_test_dylib_direct_ffi nv_runtime)

add_executable(nv_macos_os_modules_test tests/os_modules.mm Modules.mm)
target_compile_options(nv_macos_os_modules_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_compile_definitions(nv_macos_os_modules_test PRIVATE
  NV_TEST_DIRECT_FFI_DYLIB="$<TARGET_FILE:nv_test_dylib_direct_ffi>"
)
target_link_libraries(nv_macos_os_modules_test PRIVATE nv_test_macos_shell nv::host_test_support ${NV_APPLE_OS_MODULE_TARGETS})
nv_configure_host_modules(TARGET nv_macos_os_modules_test HOST macos SCOPE PRIVATE EXPLICIT_MODULES MODULES "camera;notifications;web-auth")
add_dependencies(nv_macos_os_modules_test nv_test_dylib_direct_ffi)
add_test(NAME macos_os_modules_test COMMAND nv_macos_os_modules_test)

add_executable(nv_linking_pending_url_queue_test
  "${NV_MODULES_DIR}/linking/cxx/tests/pending_url_queue.cpp")
target_compile_options(nv_linking_pending_url_queue_test PRIVATE -Wall -Wextra -Werror)
target_link_libraries(nv_linking_pending_url_queue_test PRIVATE nv::linking_cxx nv::runtime)
add_test(NAME linking_pending_url_queue_test COMMAND nv_linking_pending_url_queue_test)

add_executable(nv_macos_desktop_menu_test tests/platform/desktop_menu.mm)
target_compile_options(nv_macos_desktop_menu_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_macos_desktop_menu_test PRIVATE nv_test_macos_shell nv::desktop_menu_apple)
add_test(NAME macos_desktop_menu_test COMMAND nv_macos_desktop_menu_test)

add_executable(nv_macos_app_scene_test tests/platform/app_scene.mm Modules.mm)
target_compile_options(nv_macos_app_scene_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_macos_app_scene_test PRIVATE nv_test_macos_shell ${NV_APPLE_OS_MODULE_TARGETS})
nv_configure_host_modules(TARGET nv_macos_app_scene_test HOST macos SCOPE PRIVATE EXPLICIT_MODULES MODULES "")
add_test(NAME macos_app_scene_test COMMAND nv_macos_app_scene_test)

add_executable(nv_apple_image_cache_test "${NV_MODULES_DIR}/image/apple/Tests/cache.mm")
target_compile_options(nv_apple_image_cache_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_apple_image_cache_test PRIVATE nv::image_apple nv_test_macos_shell "-framework UniformTypeIdentifiers")
add_test(NAME apple_image_cache_test COMMAND nv_apple_image_cache_test)

add_executable(nv_apple_image_plugin_test "${NV_MODULES_DIR}/image/apple/Tests/plugin.mm")
target_compile_options(nv_apple_image_plugin_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_apple_image_plugin_test PRIVATE nv::image_apple nv_test_macos_shell "-framework UniformTypeIdentifiers")
add_test(NAME apple_image_plugin_test COMMAND nv_apple_image_plugin_test)

add_executable(nv_apple_text_input_plugin_test
  "${NV_MODULES_DIR}/text-input/apple/Tests/plugin.mm"
  "${NV_MODULES_DIR}/text-input/apple/Tests/lifecycle.mm"
  "${NV_MODULES_DIR}/text-input/apple/Tests/selection.mm"
)
target_compile_options(nv_apple_text_input_plugin_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_apple_text_input_plugin_test PRIVATE nv::text_input_apple nv_test_macos_shell)
add_test(NAME apple_text_input_plugin_test COMMAND nv_apple_text_input_plugin_test)

add_executable(nv_apple_button_plugin_test
  "${NV_MODULES_DIR}/button/apple/Tests/plugin.mm"
)
target_compile_options(nv_apple_button_plugin_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_apple_button_plugin_test PRIVATE nv::button_apple nv_test_macos_shell)
add_test(NAME apple_button_plugin_test COMMAND nv_apple_button_plugin_test)

add_executable(nv_apple_toggle_plugin_test
  "${NV_MODULES_DIR}/toggle/apple/Tests/plugin.mm"
)
target_compile_options(nv_apple_toggle_plugin_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_apple_toggle_plugin_test PRIVATE nv::toggle_apple nv_test_macos_shell)
add_test(NAME apple_toggle_plugin_test COMMAND nv_apple_toggle_plugin_test)

add_executable(nv_apple_progress_plugin_test
  "${NV_MODULES_DIR}/progress/apple/Tests/plugin.mm"
)
target_compile_options(nv_apple_progress_plugin_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_apple_progress_plugin_test PRIVATE nv::progress_apple nv_test_macos_shell)
add_test(NAME apple_progress_plugin_test COMMAND nv_apple_progress_plugin_test)

add_executable(nv_apple_checkbox_plugin_test
  "${NV_MODULES_DIR}/checkbox/apple/Tests/plugin.mm"
)
target_compile_options(nv_apple_checkbox_plugin_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_apple_checkbox_plugin_test PRIVATE nv::checkbox_apple nv_test_macos_shell)
add_test(NAME apple_checkbox_plugin_test COMMAND nv_apple_checkbox_plugin_test)

add_executable(nv_apple_slider_plugin_test
  "${NV_MODULES_DIR}/slider/apple/Tests/plugin.mm"
)
target_compile_options(nv_apple_slider_plugin_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_apple_slider_plugin_test PRIVATE nv::slider_apple nv_test_macos_shell)
add_test(NAME apple_slider_plugin_test COMMAND nv_apple_slider_plugin_test)

add_executable(nv_apple_select_plugin_test
  "${NV_MODULES_DIR}/select/apple/Tests/plugin.mm"
)
target_compile_options(nv_apple_select_plugin_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_apple_select_plugin_test PRIVATE nv::select_apple nv_test_macos_shell)
add_test(NAME apple_select_plugin_test COMMAND nv_apple_select_plugin_test)

add_executable(nv_apple_date_picker_plugin_test
  "${NV_MODULES_DIR}/date-picker/apple/Tests/plugin.mm"
)
target_compile_options(nv_apple_date_picker_plugin_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_apple_date_picker_plugin_test PRIVATE nv::date_picker_apple nv_test_macos_shell)
add_test(NAME apple_date_picker_plugin_test COMMAND nv_apple_date_picker_plugin_test)

add_executable(nv_apple_time_picker_plugin_test
  "${NV_MODULES_DIR}/time-picker/apple/Tests/plugin.mm"
)
target_compile_options(nv_apple_time_picker_plugin_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_apple_time_picker_plugin_test PRIVATE nv::time_picker_apple nv_test_macos_shell)
add_test(NAME apple_time_picker_plugin_test COMMAND nv_apple_time_picker_plugin_test)

add_executable(nv_apple_stepper_plugin_test
  "${NV_MODULES_DIR}/stepper/apple/Tests/plugin.mm"
)
target_compile_options(nv_apple_stepper_plugin_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_apple_stepper_plugin_test PRIVATE nv::stepper_apple nv_test_macos_shell)
add_test(NAME apple_stepper_plugin_test COMMAND nv_apple_stepper_plugin_test)

add_executable(nv_apple_segmented_control_plugin_test
  "${NV_MODULES_DIR}/segmented-control/apple/Tests/plugin.mm"
)
target_compile_options(nv_apple_segmented_control_plugin_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_apple_segmented_control_plugin_test PRIVATE nv::segmented_control_apple nv_test_macos_shell)
add_test(NAME apple_segmented_control_plugin_test COMMAND nv_apple_segmented_control_plugin_test)

add_executable(nv_apple_color_picker_plugin_test
  "${NV_MODULES_DIR}/color-picker/apple/Tests/plugin.mm"
)
target_compile_options(nv_apple_color_picker_plugin_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_apple_color_picker_plugin_test PRIVATE nv::color_picker_apple nv_test_macos_shell)
add_test(NAME apple_color_picker_plugin_test COMMAND nv_apple_color_picker_plugin_test)

add_executable(nv_apple_context_menu_plugin_test
  "${NV_MODULES_DIR}/context-menu/apple/Tests/plugin.mm"
)
target_compile_options(nv_apple_context_menu_plugin_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_apple_context_menu_plugin_test PRIVATE nv::context_menu_apple nv_test_macos_shell)
add_test(NAME apple_context_menu_plugin_test COMMAND nv_apple_context_menu_plugin_test)

add_executable(nv_apple_gpu_canvas_plugin_test
  "${NV_MODULES_DIR}/gpu-canvas/apple/Tests/plugin.mm")
target_compile_options(nv_apple_gpu_canvas_plugin_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_apple_gpu_canvas_plugin_test PRIVATE nv::gpu_canvas_apple nv_test_macos_shell)
add_test(NAME apple_gpu_canvas_plugin_test COMMAND nv_apple_gpu_canvas_plugin_test)

add_executable(nv_apple_native_component_test
  "${NV_MODULES_DIR}/native-component/apple/Tests/behavior.mm")
target_compile_options(nv_apple_native_component_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nv_apple_native_component_test PRIVATE nv::native_component_apple nv_test_macos_shell)
add_test(NAME apple_native_component_test COMMAND nv_apple_native_component_test)

if(NV_ENABLE_COMPANION)
  add_executable(nv_companion_apple_test
    "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/framework/companion/apple/tests/bridge.mm")
  target_compile_options(nv_companion_apple_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
  target_link_libraries(nv_companion_apple_test PRIVATE nv::companion_apple nv_test_macos_shell)
  add_test(NAME companion_apple_test COMMAND nv_companion_apple_test)
  nv_host_sanitize(nv_companion_apple nv_companion_apple_test)
endif()

nv_host_sanitize(
  nv_backend_apple
  nv_test_macos_shell
  nv_clipboard_apple
  nv_filesystem_apple
  nv_secure_store_apple
  nv_linking_apple
  nv_system_env_apple
  nv_haptics_apple
  nv_svg_apple
  nv_canvas_apple
  nv_image_apple
  nv_text_input_apple
  nv_button_apple
  nv_toggle_apple
  nv_gauge_apple
  nv_progress_apple
  nv_checkbox_apple
  nv_slider_apple
  nv_select_apple
  nv_date_picker_apple
  nv_time_picker_apple
  nv_stepper_apple
  nv_segmented_control_apple
  nv_color_picker_apple
  nv_context_menu_apple
  nv_date_text_apple
  nv_charts_apple
  nv_shader_apple
  nv_glass_apple
  nv_lottie_apple
  nv_particles_apple
  nv_video_apple
  nv_video_view_apple
  nv_webview_apple
  nv_webview_view_apple
  nv_camera_apple_core
  nv_camera_apple
  nv_desktop_menu_apple
  nv_app_scene_apple
  nv_macos_shell
  nv_macos_shell_test
  nv_macos_screenshot_hot_reload_test
  nv_macos_window_manager_test
  nv_macos_native_views_test
  nv_macos_native_controls_test
  nv_apple_mobile_hints_insets_test
  nv_test_dylib_direct_ffi
  nv_macos_os_modules_test
  nv_linking_pending_url_queue_test
  nv_macos_desktop_menu_test
  nv_macos_app_scene_test
  nv_apple_image_cache_test
  nv_apple_image_plugin_test
  nv_apple_text_input_plugin_test
  nv_apple_button_plugin_test
  nv_apple_toggle_plugin_test
  nv_apple_progress_plugin_test
  nv_apple_checkbox_plugin_test
  nv_apple_slider_plugin_test
  nv_apple_select_plugin_test
  nv_apple_date_picker_plugin_test
  nv_apple_time_picker_plugin_test
  nv_apple_stepper_plugin_test
  nv_apple_segmented_control_plugin_test
  nv_apple_color_picker_plugin_test
  nv_apple_context_menu_plugin_test
  nv_native_component_apple
  nv_apple_native_component_test
  nv_gpu_canvas_host
  nv_gpu_canvas_apple
  nv_apple_gpu_canvas_plugin_test
)
