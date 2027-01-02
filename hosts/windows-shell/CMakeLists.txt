cmake_minimum_required(VERSION 3.24)
project(nv_windows_shell LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

# Default desktop shell modules (override with -DNV_MODULES="" for zero-plugin builds).
set(NV_MODULES "image;text-input;button;svg;canvas;glass;lottie;particles;gpu-canvas;shader;toggle;checkbox;slider;select;date-picker;segmented-control;color-picker;time-picker;stepper;gauge;progress;date-text;charts;notifications;share;web-auth;webview;video" CACHE STRING "Semicolon-separated NV modules linked into nv-windows-shell")

option(NV_ENABLE_COMPANION "Build nv_windows_shell in Companion Shell mode" OFF)
option(NV_WITH_RNW_FABRIC "Build the react-native-windows 0.83+ Composition Fabric component (nv_rnw_component)" OFF)
set(RNW_GENERATED_DIR "" CACHE PATH "react-native-windows C++/WinRT generated headers (winrt/Microsoft.ReactNative.Composition.h)")
set(NV_RNW_EXTRA_INCLUDE_DIRS "" CACHE STRING "Extra include directories for react-native-windows / Windows App SDK")
set(NV_RNW_LIBS "" CACHE STRING "Libraries to link when NV_WITH_RNW_FABRIC=ON")

include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NvDesktopToolkits.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NvHostStack.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NvOsModules.cmake")

add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/backends/windows"
  "${CMAKE_BINARY_DIR}/nv_backend_windows"
)

if(WIN32)
  # Build / import the Windows UI Automation (AccessKit) C-ABI cdylib (`nativeview-accessibility-windows`).
  # Built as a DLL (`cdylib`) instead of a second Rust `staticlib` so MSVC/MinGW never sees
  # duplicate Rust std / allocator symbols alongside `libnv_runtime`.
  get_filename_component(_nv_win_repo_root "${CMAKE_CURRENT_SOURCE_DIR}/../.." ABSOLUTE)
  set(NV_A11Y_WIN_PREBUILT_DLL "" CACHE FILEPATH "Optional prebuilt nativeview_accessibility_windows.dll path")
  set(NV_A11Y_WIN_PREBUILT_IMPLIB "" CACHE FILEPATH "Optional prebuilt nativeview_accessibility_windows import library path")
  set(_nv_a11y_dll_name "nativeview_accessibility_windows.dll")
  if(MSVC)
    set(_nv_a11y_implib_name "nativeview_accessibility_windows.dll.lib")
  else()
    set(_nv_a11y_implib_name "libnativeview_accessibility_windows.dll.a")
  endif()
  if(NV_A11Y_WIN_PREBUILT_DLL AND NV_A11Y_WIN_PREBUILT_IMPLIB)
    set(_nv_a11y_dll_path "${NV_A11Y_WIN_PREBUILT_DLL}")
    set(_nv_a11y_implib_path "${NV_A11Y_WIN_PREBUILT_IMPLIB}")
    set(_nv_a11y_is_multiconfig FALSE)
  else()
    find_program(_nv_a11y_cargo_bin cargo
      HINTS "$ENV{CARGO_HOME}/bin" "$ENV{HOME}/.cargo/bin" "$ENV{USERPROFILE}/.cargo/bin")
    if(DEFINED ENV{CARGO_TARGET_DIR} AND NOT "$ENV{CARGO_TARGET_DIR}" STREQUAL "")
      set(_nv_a11y_target_dir "$ENV{CARGO_TARGET_DIR}")
    else()
      set(_nv_a11y_target_dir "${_nv_win_repo_root}/target")
    endif()
    set(_nv_a11y_cargo_args rustc --locked -p nativeview-accessibility-windows --lib --crate-type cdylib)
    if(NV_RUNTIME_CARGO_TARGET)
      list(APPEND _nv_a11y_cargo_args --target "${NV_RUNTIME_CARGO_TARGET}")
      set(_nv_a11y_target_prefix "${_nv_a11y_target_dir}/${NV_RUNTIME_CARGO_TARGET}")
    else()
      set(_nv_a11y_target_prefix "${_nv_a11y_target_dir}")
    endif()
    if("${NV_RUNTIME_PROFILE}" STREQUAL "" AND CMAKE_CONFIGURATION_TYPES)
      set(_nv_a11y_is_multiconfig TRUE)
      set(_nv_a11y_debug_dll "${_nv_a11y_target_prefix}/debug/${_nv_a11y_dll_name}")
      set(_nv_a11y_debug_implib "${_nv_a11y_target_prefix}/debug/${_nv_a11y_implib_name}")
      set(_nv_a11y_release_dll "${_nv_a11y_target_prefix}/release/${_nv_a11y_dll_name}")
      set(_nv_a11y_release_implib "${_nv_a11y_target_prefix}/release/${_nv_a11y_implib_name}")
      add_custom_target(nv_a11y_win_cargo_build
        COMMAND "${_nv_a11y_cargo_bin}" ${_nv_a11y_cargo_args} $<$<NOT:$<CONFIG:Debug>>:--release>
        WORKING_DIRECTORY "${_nv_win_repo_root}"
        BYPRODUCTS "${_nv_a11y_debug_dll}" "${_nv_a11y_debug_implib}"
                   "${_nv_a11y_release_dll}" "${_nv_a11y_release_implib}"
        COMMENT "Building nativeview-accessibility-windows cdylib ($<CONFIG>)"
        COMMAND_EXPAND_LISTS
        VERBATIM
      )
    else()
      set(_nv_a11y_is_multiconfig FALSE)
      string(TOLOWER "${CMAKE_BUILD_TYPE}" _nv_a11y_bt)
      if("${NV_RUNTIME_PROFILE}" STREQUAL "release" OR
         ("${NV_RUNTIME_PROFILE}" STREQUAL "" AND (_nv_a11y_bt STREQUAL "release" OR _nv_a11y_bt STREQUAL "relwithdebinfo" OR _nv_a11y_bt STREQUAL "minsizerel")))
        set(_nv_a11y_profile "release")
        list(APPEND _nv_a11y_cargo_args --release)
      else()
        set(_nv_a11y_profile "debug")
      endif()
      set(_nv_a11y_dll_path "${_nv_a11y_target_prefix}/${_nv_a11y_profile}/${_nv_a11y_dll_name}")
      set(_nv_a11y_implib_path "${_nv_a11y_target_prefix}/${_nv_a11y_profile}/${_nv_a11y_implib_name}")
      add_custom_target(nv_a11y_win_cargo_build
        COMMAND "${_nv_a11y_cargo_bin}" ${_nv_a11y_cargo_args}
        WORKING_DIRECTORY "${_nv_win_repo_root}"
        BYPRODUCTS "${_nv_a11y_dll_path}" "${_nv_a11y_implib_path}"
        COMMENT "Building nativeview-accessibility-windows cdylib (${_nv_a11y_profile})"
        COMMAND_EXPAND_LISTS
        VERBATIM
      )
    endif()
  endif()
  add_library(nativeview_accessibility_windows SHARED IMPORTED GLOBAL)
  if(_nv_a11y_is_multiconfig)
    set_target_properties(nativeview_accessibility_windows PROPERTIES
      IMPORTED_CONFIGURATIONS "DEBUG;RELEASE;RELWITHDEBINFO;MINSIZEREL"
      IMPORTED_LOCATION_DEBUG "${_nv_a11y_debug_dll}"
      IMPORTED_IMPLIB_DEBUG "${_nv_a11y_debug_implib}"
      IMPORTED_LOCATION_RELEASE "${_nv_a11y_release_dll}"
      IMPORTED_IMPLIB_RELEASE "${_nv_a11y_release_implib}"
      IMPORTED_LOCATION_RELWITHDEBINFO "${_nv_a11y_release_dll}"
      IMPORTED_IMPLIB_RELWITHDEBINFO "${_nv_a11y_release_implib}"
      IMPORTED_LOCATION_MINSIZEREL "${_nv_a11y_release_dll}"
      IMPORTED_IMPLIB_MINSIZEREL "${_nv_a11y_release_implib}"
      INTERFACE_INCLUDE_DIRECTORIES "${_nv_win_repo_root}/packages/modules/accessibility/windows/include"
    )
  else()
    set_target_properties(nativeview_accessibility_windows PROPERTIES
      IMPORTED_LOCATION "${_nv_a11y_dll_path}"
      IMPORTED_IMPLIB "${_nv_a11y_implib_path}"
      INTERFACE_INCLUDE_DIRECTORIES "${_nv_win_repo_root}/packages/modules/accessibility/windows/include"
    )
  endif()
  if(TARGET nv_a11y_win_cargo_build)
    add_dependencies(nativeview_accessibility_windows nv_a11y_win_cargo_build)
  endif()
endif()

# react-native-windows Fabric component: an optional layer ON TOP of the backend (the backend never
# depends on it).
if(NV_WITH_RNW_FABRIC)
  if(NOT WIN32)
    message(FATAL_ERROR "NV_WITH_RNW_FABRIC=ON is only supported on Windows")
  endif()
  add_library(nv_rnw_component STATIC RnwComponentView.cpp)
  target_include_directories(nv_rnw_component PUBLIC ${CMAKE_CURRENT_SOURCE_DIR})
  # The header / TU guard on this define: without it the target compiles to nothing.
  target_compile_definitions(nv_rnw_component PUBLIC NV_WITH_RNW_FABRIC=1)
  nv_set_desktop_warnings(nv_rnw_component)
  target_link_libraries(nv_rnw_component PUBLIC nv::backend_windows windowsapp ${NV_RNW_LIBS})
  if(RNW_GENERATED_DIR)
    target_include_directories(nv_rnw_component PUBLIC "${RNW_GENERATED_DIR}")
  endif()
  if(NV_RNW_EXTRA_INCLUDE_DIRS)
    target_include_directories(nv_rnw_component PUBLIC ${NV_RNW_EXTRA_INCLUDE_DIRS})
  endif()
endif()

if(WIN32)
  add_executable(nv_windows_shell main.cpp)
  nv_set_desktop_warnings(nv_windows_shell)
  if(MINGW)  # `wmain` entry point (MSVC picks it up by itself)
    target_link_options(nv_windows_shell PRIVATE -municode)
  endif()
  target_link_libraries(nv_windows_shell PRIVATE
    nv::backend_windows
    uiautomationcore
    nativeview_accessibility_windows
  )
  nv_link_windows_os_modules(nv_windows_shell)
  option(NV_ENABLE_OTA_GUEST "Link nativeview-guest-wasm OTA guest runner when updater is enabled" ON)
  nv_module_enabled(_nv_has_updater updater)
  if(_nv_has_updater AND TARGET nv_updater_cabi)
    target_compile_definitions(nv_windows_shell PRIVATE NV_HAS_UPDATER=1)
    target_link_libraries(nv_windows_shell PRIVATE nv::updater_cabi)
    get_target_property(_nv_upd_type nv_updater_cabi TYPE)
    if(_nv_upd_type STREQUAL "SHARED_LIBRARY")
      add_custom_command(TARGET nv_windows_shell POST_BUILD
        COMMAND ${CMAKE_COMMAND} -E copy_if_different
          "$<TARGET_FILE:nv::updater_cabi>"
          "$<TARGET_FILE_DIR:nv_windows_shell>"
        COMMENT "Staging nativeview_updater.dll next to nv_windows_shell"
      )
    endif()
    set(_nv_ota_guest_cmake "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/framework/guest-wasm/cxx/NvOtaGuest.cmake")
    if(NV_ENABLE_OTA_GUEST AND EXISTS "${_nv_ota_guest_cmake}")
      include("${_nv_ota_guest_cmake}")
      if(TARGET nv_ota_guest_cabi)
        target_compile_definitions(nv_windows_shell PRIVATE NV_HAS_OTA_GUEST=1)
        target_link_libraries(nv_windows_shell PRIVATE nv::ota_guest_cabi)
        get_target_property(_nv_ota_type nv_ota_guest_cabi TYPE)
        if(_nv_ota_type STREQUAL "SHARED_LIBRARY")
          add_custom_command(TARGET nv_windows_shell POST_BUILD
            COMMAND ${CMAKE_COMMAND} -E copy_if_different
              "$<TARGET_FILE:nv::ota_guest_cabi>"
              "$<TARGET_FILE_DIR:nv_windows_shell>"
            COMMENT "Staging nativeview_guest_wasm.dll next to nv_windows_shell"
          )
        endif()
      endif()
    endif()
  endif()
  nv_link_app_scene_module(nv_windows_shell win)
  if(NV_ENABLE_COMPANION)
    add_subdirectory(
      "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/framework/companion/windows"
      "${CMAKE_BINARY_DIR}/nv_companion_windows"
    )
    target_link_libraries(nv_windows_shell PRIVATE nv::companion_windows)
    target_compile_definitions(nv_windows_shell PRIVATE NV_ENABLE_COMPANION=1)
  endif()
  add_custom_command(TARGET nv_windows_shell POST_BUILD
    COMMAND ${CMAKE_COMMAND} -E copy_if_different
      "$<TARGET_FILE:nativeview_accessibility_windows>"
      "$<TARGET_FILE_DIR:nv_windows_shell>"
    COMMENT "Staging nativeview_accessibility_windows.dll next to nv_windows_shell"
  )
  if(TARGET nv_image_cache_cabi)
    get_target_property(_nv_img_cabi_type nv_image_cache_cabi TYPE)
    if(_nv_img_cabi_type STREQUAL "SHARED_LIBRARY")
      add_custom_command(TARGET nv_windows_shell POST_BUILD
        COMMAND ${CMAKE_COMMAND} -E copy_if_different
          "$<TARGET_FILE:nv::image_cache_cabi>"
          "$<TARGET_FILE_DIR:nv_windows_shell>"
        COMMENT "Staging nativeview_image.dll next to nv_windows_shell"
      )
    endif()
  endif()
endif()

enable_testing()

nv_add_app_module_fixtures(nv_win_fixture)
add_executable(nv_windows_shell_test
  tests/basic.cpp
  tests/rendering/media.cpp
  tests/rendering/borders.cpp
  tests/rendering/canvas_scroll.cpp
  tests/rendering/svg.cpp
  tests/controls/components.cpp
  tests/controls/toggle_progress.cpp
  tests/controls/checkbox_slider.cpp
  tests/controls/select_date_picker.cpp
  tests/controls/segmented_color_picker.cpp
  tests/controls/time_picker_stepper.cpp
  tests/rendering/leaf_measure_pointer_parity.cpp
  tests/parity.cpp
  tests/controls/text_input_spans.cpp
  tests/rendering/press_focus.cpp
  tests/rendering/top_layer.cpp
  tests/direct_modules.cpp
  tests/platform/webview_video.cpp
  tests/platform/desktop_menu.cpp
)
if(WIN32)
  target_sources(nv_windows_shell_test PRIVATE
    tests/conformance.cpp
    tests/controls/hwnd.cpp
    tests/controls/text_input_selection.cpp
    tests/rendering/d2d.cpp
    tests/rendering/d2d_parity.cpp
    tests/rendering/d2d_svg.cpp
    tests/rendering/d2d_transform.cpp
    tests/rendering/d2d_filters.cpp
    tests/rendering/d2d_corners.cpp
    tests/rendering/d2d_text_runs.cpp
    tests/rendering/content_transition.cpp
    tests/runtime_os_live.cpp
    tests/window_hooks.cpp
  )
  target_link_libraries(nv_windows_shell_test PRIVATE uiautomationcore ws2_32 nativeview_accessibility_windows)
  add_custom_command(TARGET nv_windows_shell_test POST_BUILD
    COMMAND ${CMAKE_COMMAND} -E copy_if_different
      "$<TARGET_FILE:nativeview_accessibility_windows>"
      "$<TARGET_FILE_DIR:nv_windows_shell_test>"
    COMMENT "Staging nativeview_accessibility_windows.dll next to nv_windows_shell_test"
  )
  if(TARGET nv_image_cache_cabi)
    get_target_property(_nv_img_cabi_type nv_image_cache_cabi TYPE)
    if(_nv_img_cabi_type STREQUAL "SHARED_LIBRARY")
      add_custom_command(TARGET nv_windows_shell_test POST_BUILD
        COMMAND ${CMAKE_COMMAND} -E copy_if_different
          "$<TARGET_FILE:nv::image_cache_cabi>"
          "$<TARGET_FILE_DIR:nv_windows_shell_test>"
        COMMENT "Staging nativeview_image.dll next to nv_windows_shell_test"
      )
    endif()
  endif()
endif()
nv_set_desktop_warnings(nv_windows_shell_test)
if(CMAKE_CXX_COMPILER_ID STREQUAL "MSVC")
  # Every suite already includes this header directly or via its test fixture.
  # Keep the PCH private so the backend consumer check still compiles on its own.
  target_precompile_headers(nv_windows_shell_test PRIVATE tests/helpers.hpp)
endif()
nv_use_app_module_fixtures(nv_windows_shell_test nv_win_fixture)
nv_use_direct_os_app_fixture(nv_windows_shell_test nv_win_fixture)
if(NOT TARGET nv::image_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/image/cxx" "${CMAKE_BINARY_DIR}/nv_image_cxx")
endif()
if(NOT TARGET nv::text_input_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/text-input/cxx" "${CMAKE_BINARY_DIR}/nv_text_input_cxx")
endif()
if(NOT TARGET nv::button_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/button/cxx" "${CMAKE_BINARY_DIR}/nv_button_cxx")
endif()
if(NOT TARGET nv::toggle_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/toggle/cxx" "${CMAKE_BINARY_DIR}/nv_toggle_cxx")
endif()
if(NOT TARGET nv::progress_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/progress/cxx" "${CMAKE_BINARY_DIR}/nv_progress_cxx")
endif()
if(NOT TARGET nv::checkbox_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/checkbox/cxx" "${CMAKE_BINARY_DIR}/nv_checkbox_cxx")
endif()
if(NOT TARGET nv::slider_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/slider/cxx" "${CMAKE_BINARY_DIR}/nv_slider_cxx")
endif()
if(NOT TARGET nv::select_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/select/cxx" "${CMAKE_BINARY_DIR}/nv_select_cxx")
endif()
if(NOT TARGET nv::date_picker_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/date-picker/cxx" "${CMAKE_BINARY_DIR}/nv_date_picker_cxx")
endif()
if(NOT TARGET nv::segmented_control_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/segmented-control/cxx" "${CMAKE_BINARY_DIR}/nv_segmented_control_cxx")
endif()
if(NOT TARGET nv::color_picker_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/color-picker/cxx" "${CMAKE_BINARY_DIR}/nv_color_picker_cxx")
endif()
if(NOT TARGET nv::time_picker_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/time-picker/cxx" "${CMAKE_BINARY_DIR}/nv_time_picker_cxx")
endif()
if(NOT TARGET nv::stepper_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/stepper/cxx" "${CMAKE_BINARY_DIR}/nv_stepper_cxx")
endif()
target_link_libraries(nv_windows_shell_test PRIVATE
  nv::backend_windows
  nv::image_cxx
  nv::text_input_cxx
  nv::button_cxx
  nv::toggle_cxx
  nv::progress_cxx
  nv::checkbox_cxx
  nv::slider_cxx
  nv::select_cxx
  nv::date_picker_cxx
  nv::segmented_control_cxx
  nv::color_picker_cxx
  nv::time_picker_cxx
  nv::stepper_cxx
  nv::canvas_cxx
  nv::svg_cxx
  nv::host_test_support
  nv::svg_cxx_fixture
)
nv_link_windows_os_modules(nv_windows_shell_test)
nv_link_app_scene_module(nv_windows_shell_test win)
if(NOT NV_RUNTIME_NO_DEFAULT_FEATURES)  # the runtime pairs (`wire` feature): live loopback test
  target_compile_definitions(nv_windows_shell_test PRIVATE NV_RUNTIME_TEST_HAS_WIRE=1)
endif()
add_test(NAME windows_shell_test COMMAND nv_windows_shell_test)
add_test(NAME windows_shell_selection COMMAND "${CMAKE_COMMAND}"
  "-DSHELL_TEST=$<TARGET_FILE:nv_windows_shell_test>" -P "${CMAKE_CURRENT_SOURCE_DIR}/tests/selection.cmake")

# Minimal consumer compile-check: links ONLY `nv::backend_windows` (zero `nv::{svg,canvas}_cxx`).
add_executable(nv_windows_backend_consumer_check tests/backend_consumer_check.cpp)
nv_set_desktop_warnings(nv_windows_backend_consumer_check)
target_link_libraries(nv_windows_backend_consumer_check PRIVATE nv::backend_windows)
add_test(NAME windows_backend_consumer_check COMMAND nv_windows_backend_consumer_check)

if(NOT TARGET nv::gpu_canvas_windows)
  add_subdirectory(
    "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/gpu-canvas/windows"
    "${CMAKE_BINARY_DIR}/nv_gpu_canvas_windows"
  )
endif()
add_executable(nv_windows_gpu_surface_test
  "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/gpu-canvas/windows/tests/component.cpp"
)
nv_set_desktop_warnings(nv_windows_gpu_surface_test)
target_link_libraries(nv_windows_gpu_surface_test PRIVATE nv::gpu_canvas_windows nv::backend_windows nv::host_test_support)
add_test(NAME windows_gpu_surface_test COMMAND nv_windows_gpu_surface_test)

if(NOT TARGET nv::glass_windows)
  add_subdirectory(
    "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/glass/windows"
    "${CMAKE_BINARY_DIR}/nv_glass_windows"
  )
endif()
add_executable(nv_windows_glass_test
  "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/glass/windows/tests/component.cpp"
)
nv_set_desktop_warnings(nv_windows_glass_test)
target_link_libraries(nv_windows_glass_test PRIVATE nv::glass_windows nv::backend_windows nv::host_test_support)
add_test(NAME windows_glass_test COMMAND nv_windows_glass_test)

add_executable(nv_windows_hot_reload_test tests/hot_reload.cpp)
nv_set_desktop_warnings(nv_windows_hot_reload_test)
nv_use_app_module_fixtures(nv_windows_hot_reload_test nv_win_fixture)
target_link_libraries(nv_windows_hot_reload_test PRIVATE nv::backend_windows nv::host_test_support)
add_test(NAME windows_hot_reload_test COMMAND nv_windows_hot_reload_test)
# An answer that never comes ends the test server after 120 s. This limit is for a host that hangs itself.
set_tests_properties(windows_hot_reload_test PROPERTIES TIMEOUT 300)

nv_host_sanitize(nv_backend_windows nv_windows_shell_test nv_windows_backend_consumer_check nv_gpu_canvas_host nv_gpu_canvas_windows nv_windows_gpu_surface_test nv_glass_windows nv_windows_glass_test nv_windows_hot_reload_test)
if(TARGET nv_windows_shell)
  nv_host_sanitize(nv_windows_shell)
endif()
if(TARGET nv_rnw_component)
  nv_host_sanitize(nv_rnw_component)
endif()
if(TARGET nv_companion_windows)
  nv_host_sanitize(nv_companion_windows)
endif()
