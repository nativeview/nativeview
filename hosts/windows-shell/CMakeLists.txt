cmake_minimum_required(VERSION 3.24)
project(nve_windows_shell LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

# Default desktop shell modules (override with -DNVE_MODULES="" for zero-plugin builds).
set(NVE_MODULES "image;text-input;svg;canvas;toggle;gauge;progress;date-text;charts" CACHE STRING "Semicolon-separated NVE modules linked into nve-windows-shell")

option(NVE_WITH_RNW_FABRIC "Build the react-native-windows 0.83+ Composition Fabric component (nve_rnw_component)" OFF)
set(RNW_GENERATED_DIR "" CACHE PATH "react-native-windows C++/WinRT generated headers (winrt/Microsoft.ReactNative.Composition.h)")
set(NVE_RNW_EXTRA_INCLUDE_DIRS "" CACHE STRING "Extra include directories for react-native-windows / Windows App SDK")
set(NVE_RNW_LIBS "" CACHE STRING "Libraries to link when NVE_WITH_RNW_FABRIC=ON")

include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NveDesktopToolkits.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NveHostStack.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NveOsModules.cmake")

add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/backends/windows"
  "${CMAKE_BINARY_DIR}/nve_backend_windows"
)

if(WIN32)
  # Build / import the Windows UI Automation (AccessKit) C-ABI cdylib (`nve-accessibility-windows`).
  # Built as a DLL (`cdylib`) instead of a second Rust `staticlib` so MSVC/MinGW never sees
  # duplicate Rust std / allocator symbols alongside `libnve_runtime`.
  get_filename_component(_nve_win_repo_root "${CMAKE_CURRENT_SOURCE_DIR}/../.." ABSOLUTE)
  set(NVE_A11Y_WIN_PREBUILT_DLL "" CACHE FILEPATH "Optional prebuilt nve_accessibility_windows.dll path")
  set(NVE_A11Y_WIN_PREBUILT_IMPLIB "" CACHE FILEPATH "Optional prebuilt nve_accessibility_windows import library path")
  set(_nve_a11y_dll_name "nve_accessibility_windows.dll")
  if(MSVC)
    set(_nve_a11y_implib_name "nve_accessibility_windows.dll.lib")
  else()
    set(_nve_a11y_implib_name "libnve_accessibility_windows.dll.a")
  endif()
  if(NVE_A11Y_WIN_PREBUILT_DLL AND NVE_A11Y_WIN_PREBUILT_IMPLIB)
    set(_nve_a11y_dll_path "${NVE_A11Y_WIN_PREBUILT_DLL}")
    set(_nve_a11y_implib_path "${NVE_A11Y_WIN_PREBUILT_IMPLIB}")
    set(_nve_a11y_is_multiconfig FALSE)
  else()
    find_program(_nve_a11y_cargo_bin cargo
      HINTS "$ENV{CARGO_HOME}/bin" "$ENV{HOME}/.cargo/bin" "$ENV{USERPROFILE}/.cargo/bin")
    if(DEFINED ENV{CARGO_TARGET_DIR} AND NOT "$ENV{CARGO_TARGET_DIR}" STREQUAL "")
      set(_nve_a11y_target_dir "$ENV{CARGO_TARGET_DIR}")
    else()
      set(_nve_a11y_target_dir "${_nve_win_repo_root}/target")
    endif()
    set(_nve_a11y_cargo_args rustc --locked -p nve-accessibility-windows --lib --crate-type cdylib)
    if(NVE_RUNTIME_CARGO_TARGET)
      list(APPEND _nve_a11y_cargo_args --target "${NVE_RUNTIME_CARGO_TARGET}")
      set(_nve_a11y_target_prefix "${_nve_a11y_target_dir}/${NVE_RUNTIME_CARGO_TARGET}")
    else()
      set(_nve_a11y_target_prefix "${_nve_a11y_target_dir}")
    endif()
    if("${NVE_RUNTIME_PROFILE}" STREQUAL "" AND CMAKE_CONFIGURATION_TYPES)
      set(_nve_a11y_is_multiconfig TRUE)
      set(_nve_a11y_debug_dll "${_nve_a11y_target_prefix}/debug/${_nve_a11y_dll_name}")
      set(_nve_a11y_debug_implib "${_nve_a11y_target_prefix}/debug/${_nve_a11y_implib_name}")
      set(_nve_a11y_release_dll "${_nve_a11y_target_prefix}/release/${_nve_a11y_dll_name}")
      set(_nve_a11y_release_implib "${_nve_a11y_target_prefix}/release/${_nve_a11y_implib_name}")
      add_custom_target(nve_a11y_win_cargo_build
        COMMAND "${_nve_a11y_cargo_bin}" ${_nve_a11y_cargo_args} $<$<NOT:$<CONFIG:Debug>>:--release>
        WORKING_DIRECTORY "${_nve_win_repo_root}"
        BYPRODUCTS "${_nve_a11y_debug_dll}" "${_nve_a11y_debug_implib}"
                   "${_nve_a11y_release_dll}" "${_nve_a11y_release_implib}"
        COMMENT "Building nve-accessibility-windows cdylib ($<CONFIG>)"
        COMMAND_EXPAND_LISTS
        VERBATIM
      )
    else()
      set(_nve_a11y_is_multiconfig FALSE)
      string(TOLOWER "${CMAKE_BUILD_TYPE}" _nve_a11y_bt)
      if("${NVE_RUNTIME_PROFILE}" STREQUAL "release" OR
         ("${NVE_RUNTIME_PROFILE}" STREQUAL "" AND (_nve_a11y_bt STREQUAL "release" OR _nve_a11y_bt STREQUAL "relwithdebinfo" OR _nve_a11y_bt STREQUAL "minsizerel")))
        set(_nve_a11y_profile "release")
        list(APPEND _nve_a11y_cargo_args --release)
      else()
        set(_nve_a11y_profile "debug")
      endif()
      set(_nve_a11y_dll_path "${_nve_a11y_target_prefix}/${_nve_a11y_profile}/${_nve_a11y_dll_name}")
      set(_nve_a11y_implib_path "${_nve_a11y_target_prefix}/${_nve_a11y_profile}/${_nve_a11y_implib_name}")
      add_custom_target(nve_a11y_win_cargo_build
        COMMAND "${_nve_a11y_cargo_bin}" ${_nve_a11y_cargo_args}
        WORKING_DIRECTORY "${_nve_win_repo_root}"
        BYPRODUCTS "${_nve_a11y_dll_path}" "${_nve_a11y_implib_path}"
        COMMENT "Building nve-accessibility-windows cdylib (${_nve_a11y_profile})"
        COMMAND_EXPAND_LISTS
        VERBATIM
      )
    endif()
  endif()
  add_library(nve_accessibility_windows SHARED IMPORTED GLOBAL)
  if(_nve_a11y_is_multiconfig)
    set_target_properties(nve_accessibility_windows PROPERTIES
      IMPORTED_CONFIGURATIONS "DEBUG;RELEASE;RELWITHDEBINFO;MINSIZEREL"
      IMPORTED_LOCATION_DEBUG "${_nve_a11y_debug_dll}"
      IMPORTED_IMPLIB_DEBUG "${_nve_a11y_debug_implib}"
      IMPORTED_LOCATION_RELEASE "${_nve_a11y_release_dll}"
      IMPORTED_IMPLIB_RELEASE "${_nve_a11y_release_implib}"
      IMPORTED_LOCATION_RELWITHDEBINFO "${_nve_a11y_release_dll}"
      IMPORTED_IMPLIB_RELWITHDEBINFO "${_nve_a11y_release_implib}"
      IMPORTED_LOCATION_MINSIZEREL "${_nve_a11y_release_dll}"
      IMPORTED_IMPLIB_MINSIZEREL "${_nve_a11y_release_implib}"
      INTERFACE_INCLUDE_DIRECTORIES "${_nve_win_repo_root}/packages/modules/accessibility/windows/include"
    )
  else()
    set_target_properties(nve_accessibility_windows PROPERTIES
      IMPORTED_LOCATION "${_nve_a11y_dll_path}"
      IMPORTED_IMPLIB "${_nve_a11y_implib_path}"
      INTERFACE_INCLUDE_DIRECTORIES "${_nve_win_repo_root}/packages/modules/accessibility/windows/include"
    )
  endif()
  if(TARGET nve_a11y_win_cargo_build)
    add_dependencies(nve_accessibility_windows nve_a11y_win_cargo_build)
  endif()
endif()

# react-native-windows Fabric component: an optional layer ON TOP of the backend (the backend never
# depends on it).
if(NVE_WITH_RNW_FABRIC)
  if(NOT WIN32)
    message(FATAL_ERROR "NVE_WITH_RNW_FABRIC=ON is only supported on Windows")
  endif()
  add_library(nve_rnw_component STATIC NveRnwComponentView.cpp)
  target_include_directories(nve_rnw_component PUBLIC ${CMAKE_CURRENT_SOURCE_DIR})
  # The header / TU guard on this define: without it the target compiles to nothing.
  target_compile_definitions(nve_rnw_component PUBLIC NVE_WITH_RNW_FABRIC=1)
  nve_set_desktop_warnings(nve_rnw_component)
  target_link_libraries(nve_rnw_component PUBLIC nve::backend_windows windowsapp ${NVE_RNW_LIBS})
  if(RNW_GENERATED_DIR)
    target_include_directories(nve_rnw_component PUBLIC "${RNW_GENERATED_DIR}")
  endif()
  if(NVE_RNW_EXTRA_INCLUDE_DIRS)
    target_include_directories(nve_rnw_component PUBLIC ${NVE_RNW_EXTRA_INCLUDE_DIRS})
  endif()
endif()

if(WIN32)
  add_executable(nve_windows_shell main.cpp)
  target_include_directories(nve_windows_shell PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  nve_set_desktop_warnings(nve_windows_shell)
  if(MINGW)  # `wmain` entry point (MSVC picks it up by itself)
    target_link_options(nve_windows_shell PRIVATE -municode)
  endif()
  target_link_libraries(nve_windows_shell PRIVATE
    nve::backend_windows
    uiautomationcore
    nve_accessibility_windows
  )
  nve_link_windows_os_modules(nve_windows_shell)
  nve_link_app_scene_module(nve_windows_shell win)
  add_custom_command(TARGET nve_windows_shell POST_BUILD
    COMMAND ${CMAKE_COMMAND} -E copy_if_different
      "$<TARGET_FILE:nve_accessibility_windows>"
      "$<TARGET_FILE_DIR:nve_windows_shell>"
    COMMENT "Staging nve_accessibility_windows.dll next to nve_windows_shell"
  )
  if(TARGET nve::image_cache_cabi)
    add_custom_command(TARGET nve_windows_shell POST_BUILD
      COMMAND ${CMAKE_COMMAND} -E copy_if_different
        "$<TARGET_FILE:nve::image_cache_cabi>"
        "$<TARGET_FILE_DIR:nve_windows_shell>"
      COMMENT "Staging nve_image.dll next to nve_windows_shell"
    )
  endif()
endif()

enable_testing()

nve_add_app_module_fixtures(nve_win_fixture)
add_executable(nve_windows_shell_test
  tests/windows_shell_test.cpp
  tests/windows_shell_media_test.cpp
  tests/windows_shell_canvas_scroll_test.cpp
  tests/windows_shell_svg_test.cpp
  tests/windows_shell_components_test.cpp
  tests/windows_shell_parity_test.cpp
  tests/windows_top_layer_test.cpp
  tests/windows_direct_modules_test.cpp
  tests/windows_desktop_menu_test.cpp
)
target_include_directories(nve_windows_shell_test PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
if(WIN32)
  target_sources(nve_windows_shell_test PRIVATE
    tests/windows_shell_d2d_test.cpp
    tests/windows_shell_d2d_svg_test.cpp
    tests/windows_shell_window_hooks_test.cpp
  )
  target_link_libraries(nve_windows_shell_test PRIVATE uiautomationcore nve_accessibility_windows)
  add_custom_command(TARGET nve_windows_shell_test POST_BUILD
    COMMAND ${CMAKE_COMMAND} -E copy_if_different
      "$<TARGET_FILE:nve_accessibility_windows>"
      "$<TARGET_FILE_DIR:nve_windows_shell_test>"
    COMMENT "Staging nve_accessibility_windows.dll next to nve_windows_shell_test"
  )
  if(TARGET nve::image_cache_cabi)
    add_custom_command(TARGET nve_windows_shell_test POST_BUILD
      COMMAND ${CMAKE_COMMAND} -E copy_if_different
        "$<TARGET_FILE:nve::image_cache_cabi>"
        "$<TARGET_FILE_DIR:nve_windows_shell_test>"
      COMMENT "Staging nve_image.dll next to nve_windows_shell_test"
    )
  endif()
endif()
nve_set_desktop_warnings(nve_windows_shell_test)
nve_use_app_module_fixtures(nve_windows_shell_test nve_win_fixture)
nve_use_direct_os_app_fixture(nve_windows_shell_test nve_win_fixture)
if(NOT TARGET nve::image_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/image/cxx" "${CMAKE_BINARY_DIR}/nve_image_cxx")
endif()
if(NOT TARGET nve::text_input_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/text-input/cxx" "${CMAKE_BINARY_DIR}/nve_text_input_cxx")
endif()
target_link_libraries(nve_windows_shell_test PRIVATE
  nve::backend_windows
  nve::image_cxx
  nve::text_input_cxx
  nve::canvas_cxx
  nve::svg_cxx
  nve::host_test_support
  nve::svg_cxx_fixture
)
nve_link_windows_os_modules(nve_windows_shell_test)
nve_link_app_scene_module(nve_windows_shell_test win)
if(NOT NVE_RUNTIME_NO_DEFAULT_FEATURES)  # the runtime pairs (`wire` feature): live loopback test
  target_compile_definitions(nve_windows_shell_test PRIVATE NVE_RUNTIME_TEST_HAS_WIRE=1)
endif()
add_test(NAME windows_shell_test COMMAND nve_windows_shell_test)

# Minimal consumer compile-check: links ONLY `nve::backend_windows` (zero `nve::{svg,canvas}_cxx`).
add_executable(nve_windows_backend_consumer_check tests/windows_backend_consumer_check.cpp)
nve_set_desktop_warnings(nve_windows_backend_consumer_check)
target_link_libraries(nve_windows_backend_consumer_check PRIVATE nve::backend_windows)
add_test(NAME windows_backend_consumer_check COMMAND nve_windows_backend_consumer_check)

nve_host_sanitize(nve_backend_windows nve_windows_shell_test nve_windows_backend_consumer_check)
if(TARGET nve_windows_shell)
  nve_host_sanitize(nve_windows_shell)
endif()
if(TARGET nve_rnw_component)
  nve_host_sanitize(nve_rnw_component)
endif()
