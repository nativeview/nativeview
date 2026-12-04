cmake_minimum_required(VERSION 3.24)
project(nve_macos_shell LANGUAGES C CXX OBJC OBJCXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_OBJC_STANDARD 11)
set(CMAKE_OBJC_STANDARD_REQUIRED ON)
set(CMAKE_OBJCXX_STANDARD 20)
set(CMAKE_OBJCXX_STANDARD_REQUIRED ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

set(NVE_MODULES "svg;canvas;image;text-input" CACHE STRING "Semicolon-separated optional NVE modules to link into host shells (e.g. svg;canvas;image;text-input;camera;blur;video;webview)")

# `nve::host_cxx` + `nve::runtime`.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NveHostStack.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NveOsModules.cmake")
nve_add_apple_os_modules()

set(NVE_APPLE_BACKEND_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/backends/apple")
set(NVE_MODULES_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules")

add_subdirectory("${NVE_APPLE_BACKEND_DIR}" "${CMAKE_BINARY_DIR}/nve_backend_apple")

# Optional Apple module adapters (always configured as static targets for testing via
# `NveOsModules.cmake`, but NEVER linked into `nve::backend_apple` or the default
# `nve_macos_shell` executable unless opted in via `-DNVE_MODULES=...`).
nve_add_apple_optional_modules()

add_executable(nve_macos_shell
  main.mm
  NveMacOsModules.mm
  NveMacWindowManager.mm
  RCTNveMacComponentView.mm
)
target_include_directories(nve_macos_shell PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
target_compile_options(nve_macos_shell PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nve_macos_shell PRIVATE
  nve::backend_apple
  ${NVE_APPLE_OS_MODULE_TARGETS}
)
nve_configure_host_modules(TARGET nve_macos_shell HOST macos SCOPE PRIVATE)

enable_testing()

# Test-only static helper sharing `NveMacWindowManager` + `RCTNveMacComponentView` across CTest binaries.
add_library(nve_test_macos_shell STATIC
  NveMacWindowManager.mm
  RCTNveMacComponentView.mm
)
target_include_directories(nve_test_macos_shell PUBLIC ${CMAKE_CURRENT_SOURCE_DIR})
target_compile_options(nve_test_macos_shell PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nve_test_macos_shell PUBLIC
  nve::backend_apple
  nve::app_scene_apple
)

foreach(_fixture NO_ENTRY NO_SURFACE STATEFUL CREATE_FAIL)
  string(TOLOWER "${_fixture}" _name)
  add_library(nve_test_dylib_${_name} SHARED tests/test_dylib_fixtures.cpp)
  target_compile_definitions(nve_test_dylib_${_name} PRIVATE NVE_FIXTURE_${_fixture}=1)
  target_include_directories(nve_test_dylib_${_name} PRIVATE
    "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/core/host-cxx/include" ${NVE_APPLE_BACKEND_DIR})
  target_compile_options(nve_test_dylib_${_name} PRIVATE -Wall -Wextra -Werror)
  add_dependencies(nve_test_dylib_${_name} nve_runtime)  # generated headers
endforeach()

add_executable(nve_macos_shell_test tests/macos_shell_test.mm)
target_compile_options(nve_macos_shell_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_compile_definitions(nve_macos_shell_test PRIVATE
  NVE_TEST_NO_ENTRY_DYLIB="$<TARGET_FILE:nve_test_dylib_no_entry>"
  NVE_TEST_NO_SURFACE_DYLIB="$<TARGET_FILE:nve_test_dylib_no_surface>"
  NVE_TEST_STATEFUL_DYLIB="$<TARGET_FILE:nve_test_dylib_stateful>"
  NVE_TEST_CREATE_FAIL_DYLIB="$<TARGET_FILE:nve_test_dylib_create_fail>"
)
target_link_libraries(nve_macos_shell_test PRIVATE nve_test_macos_shell nve::svg_apple nve::image_apple nve::text_input_apple)
add_dependencies(nve_macos_shell_test
  nve_test_dylib_no_entry nve_test_dylib_no_surface nve_test_dylib_stateful nve_test_dylib_create_fail)
add_test(NAME macos_shell_test COMMAND nve_macos_shell_test)

foreach(_suite parity hit_test svg paint_components top_layer external_drag text_fit)
  add_executable(nve_macos_${_suite}_test tests/macos_${_suite}_test.mm)
  target_compile_options(nve_macos_${_suite}_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
  target_link_libraries(nve_macos_${_suite}_test PRIVATE nve_test_macos_shell)
  add_test(NAME macos_${_suite}_test COMMAND nve_macos_${_suite}_test)
  nve_host_sanitize(nve_macos_${_suite}_test)  # every suite of this loop, so a new one cannot miss it
endforeach()
target_link_libraries(nve_macos_parity_test PRIVATE nve::canvas_apple nve::canvas_cxx)
target_link_libraries(nve_macos_svg_test PRIVATE nve::svg_apple nve::svg_cxx_fixture)
target_link_libraries(nve_macos_top_layer_test PRIVATE nve::text_input_apple)
target_link_libraries(nve_macos_text_fit_test PRIVATE nve::text_input_apple)
target_link_libraries(nve_macos_paint_components_test PRIVATE
  nve::toggle_apple nve::gauge_apple nve::progress_apple nve::date_text_apple nve::charts_apple)

add_executable(nve_macos_window_manager_test tests/window_manager_test.mm)
target_compile_options(nve_macos_window_manager_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nve_macos_window_manager_test PRIVATE nve_test_macos_shell)
add_test(NAME macos_window_manager_test COMMAND nve_macos_window_manager_test)

add_executable(nve_macos_native_views_test tests/macos_native_views_test.mm)
target_compile_options(nve_macos_native_views_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nve_macos_native_views_test PRIVATE
  nve_test_macos_shell
  nve::blur_apple
  nve::video_view_apple
  nve::webview_view_apple
  nve::camera_apple
)
add_test(NAME macos_native_views_test COMMAND nve_macos_native_views_test)

add_executable(nve_apple_mobile_hints_insets_test tests/apple_mobile_hints_insets_test.mm)
target_compile_options(nve_apple_mobile_hints_insets_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nve_apple_mobile_hints_insets_test PRIVATE nve_test_macos_shell)
add_test(NAME apple_mobile_hints_insets_test COMMAND nve_apple_mobile_hints_insets_test)

# Compile the `dlopen`'d test fixture with `OBJCXX` so it always uses the exact same compiler and
# ASan runtime as `nve_macos_os_modules_test` even when `CMAKE_CXX_COMPILER` (AppleClang) differs
# from `CMAKE_OBJCXX_COMPILER` (Homebrew LLVM).
set_source_files_properties(tests/test_direct_ffi_app.cpp PROPERTIES LANGUAGE OBJCXX)
add_library(nve_test_dylib_direct_ffi SHARED tests/test_direct_ffi_app.cpp)
set_target_properties(nve_test_dylib_direct_ffi PROPERTIES LINKER_LANGUAGE OBJCXX)
target_compile_options(nve_test_dylib_direct_ffi PRIVATE -Wall -Wextra -Werror -fvisibility=hidden -fvisibility-inlines-hidden)
target_link_libraries(nve_test_dylib_direct_ffi PRIVATE
  nve::clipboard_cxx
  nve::filesystem_cxx
  nve::secure_store_cxx
  nve::linking_cxx
  nve::system_env_cxx
  nve::haptics_cxx
)
add_dependencies(nve_test_dylib_direct_ffi nve_runtime)

add_executable(nve_macos_os_modules_test tests/macos_os_modules_test.mm NveMacOsModules.mm)
target_compile_options(nve_macos_os_modules_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_compile_definitions(nve_macos_os_modules_test PRIVATE
  NVE_TEST_DIRECT_FFI_DYLIB="$<TARGET_FILE:nve_test_dylib_direct_ffi>"
)
target_link_libraries(nve_macos_os_modules_test PRIVATE nve_test_macos_shell ${NVE_APPLE_OS_MODULE_TARGETS})
nve_configure_host_modules(TARGET nve_macos_os_modules_test HOST macos SCOPE PRIVATE EXPLICIT_MODULES MODULES "camera")
add_dependencies(nve_macos_os_modules_test nve_test_dylib_direct_ffi)
add_test(NAME macos_os_modules_test COMMAND nve_macos_os_modules_test)

add_executable(nve_linking_pending_url_queue_test
  "${NVE_MODULES_DIR}/linking/cxx/tests/pending_url_queue_test.cpp")
target_compile_options(nve_linking_pending_url_queue_test PRIVATE -Wall -Wextra -Werror)
target_link_libraries(nve_linking_pending_url_queue_test PRIVATE nve::linking_cxx nve::runtime)
add_test(NAME linking_pending_url_queue_test COMMAND nve_linking_pending_url_queue_test)

add_executable(nve_macos_desktop_menu_test tests/macos_desktop_menu_test.mm)
target_compile_options(nve_macos_desktop_menu_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nve_macos_desktop_menu_test PRIVATE nve_test_macos_shell nve::desktop_menu_apple)
add_test(NAME macos_desktop_menu_test COMMAND nve_macos_desktop_menu_test)

add_executable(nve_macos_app_scene_test tests/macos_app_scene_test.mm NveMacOsModules.mm)
target_compile_options(nve_macos_app_scene_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nve_macos_app_scene_test PRIVATE nve_test_macos_shell ${NVE_APPLE_OS_MODULE_TARGETS})
nve_configure_host_modules(TARGET nve_macos_app_scene_test HOST macos SCOPE PRIVATE EXPLICIT_MODULES MODULES "")
add_test(NAME macos_app_scene_test COMMAND nve_macos_app_scene_test)

add_executable(nve_apple_image_cache_test "${NVE_MODULES_DIR}/image/apple/Tests/apple_image_cache_test.mm")
target_compile_options(nve_apple_image_cache_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nve_apple_image_cache_test PRIVATE nve::image_apple nve_test_macos_shell "-framework UniformTypeIdentifiers")
add_test(NAME apple_image_cache_test COMMAND nve_apple_image_cache_test)

add_executable(nve_apple_image_plugin_test "${NVE_MODULES_DIR}/image/apple/Tests/apple_image_plugin_test.mm")
target_compile_options(nve_apple_image_plugin_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nve_apple_image_plugin_test PRIVATE nve::image_apple nve_test_macos_shell "-framework UniformTypeIdentifiers")
add_test(NAME apple_image_plugin_test COMMAND nve_apple_image_plugin_test)

add_executable(nve_apple_text_input_plugin_test
  "${NVE_MODULES_DIR}/text-input/apple/Tests/apple_text_input_plugin_test.mm"
  "${NVE_MODULES_DIR}/text-input/apple/Tests/apple_text_input_lifecycle_test.mm"
)
target_compile_options(nve_apple_text_input_plugin_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_include_directories(nve_apple_text_input_plugin_test PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/tests")
target_link_libraries(nve_apple_text_input_plugin_test PRIVATE nve::text_input_apple nve_test_macos_shell)
add_test(NAME apple_text_input_plugin_test COMMAND nve_apple_text_input_plugin_test)

nve_host_sanitize(
  nve_backend_apple
  nve_test_macos_shell
  nve_clipboard_apple
  nve_filesystem_apple
  nve_secure_store_apple
  nve_linking_apple
  nve_system_env_apple
  nve_haptics_apple
  nve_svg_apple
  nve_canvas_apple
  nve_image_apple
  nve_text_input_apple
  nve_toggle_apple
  nve_gauge_apple
  nve_progress_apple
  nve_date_text_apple
  nve_charts_apple
  nve_blur_apple
  nve_video_apple
  nve_video_view_apple
  nve_webview_apple
  nve_webview_view_apple
  nve_camera_apple_core
  nve_camera_apple
  nve_desktop_menu_apple
  nve_app_scene_apple
  nve_macos_shell
  nve_macos_shell_test
  nve_macos_window_manager_test
  nve_macos_native_views_test
  nve_apple_mobile_hints_insets_test
  nve_test_dylib_direct_ffi
  nve_macos_os_modules_test
  nve_linking_pending_url_queue_test
  nve_macos_desktop_menu_test
  nve_macos_app_scene_test
  nve_apple_image_cache_test
  nve_apple_image_plugin_test
  nve_apple_text_input_plugin_test
)
