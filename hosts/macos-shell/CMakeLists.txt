cmake_minimum_required(VERSION 3.24)
project(nve_macos_shell LANGUAGES C CXX OBJC OBJCXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_OBJC_STANDARD 11)
set(CMAKE_OBJC_STANDARD_REQUIRED ON)
set(CMAKE_OBJCXX_STANDARD 20)
set(CMAKE_OBJCXX_STANDARD_REQUIRED ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

option(NVE_ENABLE_NATIVE_VIEWS "Enable opt-in Apple native views (blur, video, webview)" OFF)
option(NVE_ENABLE_CAMERA "Enable opt-in Apple VisionCamera adapter" OFF)

# `nve::host_cxx` + `nve::runtime` + `nve::canvas_cxx` (libnve_runtime staticlib + generated ABI /
# table headers + flat `nve.canvas` draw-list codec).
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NveHostStack.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NveOsModules.cmake")
nve_add_apple_os_modules()

set(NVE_APPLE_COMMON_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../apple-common")
set(NVE_APPLE_CORE_DIR "${NVE_APPLE_COMMON_DIR}/Sources/NveAppleCore")
set(NVE_MODULES_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules")

# Optional Apple module adapters (always configured as static targets for testing, but NEVER linked
# into `nve_macos_shell_lib` or the default `nve_macos_shell` executable unless explicitly opted in).
if(NOT TARGET nve::blur_apple)
  add_subdirectory("${NVE_MODULES_DIR}/blur/apple" "${CMAKE_CURRENT_BINARY_DIR}/modules/blur_apple")
endif()
if(NOT TARGET nve::video_view_apple)
  add_subdirectory("${NVE_MODULES_DIR}/video/apple" "${CMAKE_CURRENT_BINARY_DIR}/modules/video_view_apple")
endif()
if(NOT TARGET nve::webview_view_apple)
  add_subdirectory("${NVE_MODULES_DIR}/webview/apple" "${CMAKE_CURRENT_BINARY_DIR}/modules/webview_view_apple")
endif()
if(NOT TARGET nve::camera_apple)
  add_subdirectory("${NVE_MODULES_DIR}/camera/apple" "${CMAKE_CURRENT_BINARY_DIR}/modules/camera_apple")
endif()

add_library(nve_macos_shell_lib STATIC
  "${NVE_APPLE_CORE_DIR}/nve_apple_cg_draw_core.m"
  "${NVE_APPLE_CORE_DIR}/nve_apple_image_decoder.m"
  "${NVE_APPLE_CORE_DIR}/nve_apple_image_core.m"
  "${NVE_APPLE_CORE_DIR}/nve_apple_text_core.m"
  "${NVE_APPLE_CORE_DIR}/nve_apple_text_hints_core.m"
  "${NVE_APPLE_COMMON_DIR}/NveAppleImageCache.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleValueBridge.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleSupport.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleTextLayout.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleTextInputHints.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleKeyboardObserver.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleCanvasView.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleSvgView.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleSceneNodes.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleSceneReconciler.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleTopLayer.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleComponentHost.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleComponentHost+MemoryPressure.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleComponentHost+Session.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleComponentHost+TopLayer.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleComponentViewBase.mm"
  NveMacInputField.mm
  NveMacLabelField.mm
  NveMacWindowManager.mm
  RCTNveMacComponentView.mm
)
target_include_directories(nve_macos_shell_lib PUBLIC ${CMAKE_CURRENT_SOURCE_DIR} ${NVE_APPLE_COMMON_DIR} "${NVE_APPLE_CORE_DIR}/include")
target_compile_options(nve_macos_shell_lib PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nve_macos_shell_lib PUBLIC
  nve::runtime
  nve::app_scene_apple
  nve::canvas_cxx
  nve::svg_cxx
  "-framework Cocoa"
  "-framework QuartzCore"
  "-framework CoreText"
  "-framework ImageIO"
)
# Keep Objective-C categories (e.g. `NveAppleComponentHost (Session)`) of this static library.
target_link_options(nve_macos_shell_lib INTERFACE -ObjC)

add_executable(nve_macos_shell main.mm NveMacOsModules.mm)
target_compile_options(nve_macos_shell PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nve_macos_shell PRIVATE nve_macos_shell_lib ${NVE_APPLE_OS_MODULE_TARGETS})
if(NVE_ENABLE_NATIVE_VIEWS)
  target_compile_definitions(nve_macos_shell PRIVATE NVE_ENABLE_NATIVE_VIEWS=1)
  target_link_libraries(nve_macos_shell PRIVATE nve::blur_apple nve::video_view_apple nve::webview_view_apple)
endif()
if(NVE_ENABLE_CAMERA)
  target_compile_definitions(nve_macos_shell PRIVATE NVE_ENABLE_CAMERA=1)
  target_link_libraries(nve_macos_shell PRIVATE nve::camera_apple)
endif()

enable_testing()

foreach(_fixture NO_ENTRY NO_SURFACE STATEFUL CREATE_FAIL)
  string(TOLOWER "${_fixture}" _name)
  add_library(nve_test_dylib_${_name} SHARED tests/test_dylib_fixtures.cpp)
  target_compile_definitions(nve_test_dylib_${_name} PRIVATE NVE_FIXTURE_${_fixture}=1)
  target_include_directories(nve_test_dylib_${_name} PRIVATE
    "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/core/host-cxx/include" ${NVE_APPLE_COMMON_DIR})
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
target_link_libraries(nve_macos_shell_test PRIVATE nve_macos_shell_lib)
add_dependencies(nve_macos_shell_test
  nve_test_dylib_no_entry nve_test_dylib_no_surface nve_test_dylib_stateful nve_test_dylib_create_fail)
add_test(NAME macos_shell_test COMMAND nve_macos_shell_test)

foreach(_suite parity hit_test svg top_layer external_drag text_fit)
  add_executable(nve_macos_${_suite}_test tests/macos_${_suite}_test.mm)
  target_compile_options(nve_macos_${_suite}_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
  target_link_libraries(nve_macos_${_suite}_test PRIVATE nve_macos_shell_lib)
  add_test(NAME macos_${_suite}_test COMMAND nve_macos_${_suite}_test)
  nve_host_sanitize(nve_macos_${_suite}_test)  # every suite of this loop, so a new one cannot miss it
endforeach()
target_link_libraries(nve_macos_svg_test PRIVATE nve::svg_cxx_fixture)

add_executable(nve_macos_window_manager_test tests/window_manager_test.mm)
target_compile_options(nve_macos_window_manager_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nve_macos_window_manager_test PRIVATE nve_macos_shell_lib)
add_test(NAME macos_window_manager_test COMMAND nve_macos_window_manager_test)

add_executable(nve_macos_native_views_test tests/macos_native_views_test.mm)
target_compile_options(nve_macos_native_views_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nve_macos_native_views_test PRIVATE
  nve_macos_shell_lib
  nve::blur_apple
  nve::video_view_apple
  nve::webview_view_apple
  nve::camera_apple
)
add_test(NAME macos_native_views_test COMMAND nve_macos_native_views_test)

add_executable(nve_apple_mobile_hints_insets_test tests/apple_mobile_hints_insets_test.mm)
target_compile_options(nve_apple_mobile_hints_insets_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nve_apple_mobile_hints_insets_test PRIVATE nve_macos_shell_lib)
add_test(NAME apple_mobile_hints_insets_test COMMAND nve_apple_mobile_hints_insets_test)

add_library(nve_test_dylib_direct_ffi SHARED tests/test_direct_ffi_app.cpp)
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
  NVE_ENABLE_CAMERA=1
)
target_link_libraries(nve_macos_os_modules_test PRIVATE nve_macos_shell_lib ${NVE_APPLE_OS_MODULE_TARGETS} nve::camera_apple_core)
add_dependencies(nve_macos_os_modules_test nve_test_dylib_direct_ffi)
add_test(NAME macos_os_modules_test COMMAND nve_macos_os_modules_test)

add_executable(nve_linking_pending_url_queue_test
  "${NVE_MODULES_DIR}/linking/cxx/tests/pending_url_queue_test.cpp")
target_compile_options(nve_linking_pending_url_queue_test PRIVATE -Wall -Wextra -Werror)
target_link_libraries(nve_linking_pending_url_queue_test PRIVATE nve::linking_cxx nve::runtime)
add_test(NAME linking_pending_url_queue_test COMMAND nve_linking_pending_url_queue_test)

add_executable(nve_macos_desktop_menu_test tests/macos_desktop_menu_test.mm)
target_compile_options(nve_macos_desktop_menu_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nve_macos_desktop_menu_test PRIVATE nve_macos_shell_lib nve::desktop_menu_apple)
add_test(NAME macos_desktop_menu_test COMMAND nve_macos_desktop_menu_test)

add_executable(nve_macos_app_scene_test tests/macos_app_scene_test.mm NveMacOsModules.mm)
target_compile_options(nve_macos_app_scene_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nve_macos_app_scene_test PRIVATE nve_macos_shell_lib ${NVE_APPLE_OS_MODULE_TARGETS})
add_test(NAME macos_app_scene_test COMMAND nve_macos_app_scene_test)

add_executable(nve_apple_image_cache_test tests/apple_image_cache_test.mm)
target_compile_options(nve_apple_image_cache_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nve_apple_image_cache_test PRIVATE nve_macos_shell_lib "-framework UniformTypeIdentifiers")
add_test(NAME apple_image_cache_test COMMAND nve_apple_image_cache_test)

nve_host_sanitize(
  nve_macos_shell_lib
  nve_clipboard_apple
  nve_filesystem_apple
  nve_secure_store_apple
  nve_linking_apple
  nve_system_env_apple
  nve_haptics_apple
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
)
