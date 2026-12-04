# Shared desktop toolkit discovery and warning helpers for `packages/backends/{gtk,qt,windows}`
# and `hosts/{gtk,qt,windows}-shell` (single-sourced to avoid duplicated CMake boilerplate).

include_guard(GLOBAL)

# Applies strict compiler warning flags directly to `${target}` for desktop C++ targets.
# Pass `QT_MSVC` for Qt targets on MSVC (also defines `NOMINMAX` and `WIN32_LEAN_AND_MEAN`).
function(nve_set_desktop_warnings target)
  cmake_parse_arguments(_arg "QT_MSVC" "" "" ${ARGN})
  if(MSVC)
    target_compile_options(${target} PRIVATE /W4 /WX /utf-8 /Zc:__cplusplus /permissive-)
    if(_arg_QT_MSVC)
      target_compile_definitions(${target} PRIVATE NOMINMAX WIN32_LEAN_AND_MEAN)
    endif()
  else()
    target_compile_options(${target} PRIVATE -Wall -Wextra -Werror)
  endif()
endfunction()

# Defines a desktop `PaintComponent` / `NativeViewComponent` static module leaf target.
# Usage:
#   nve_define_desktop_component_module(
#     TARGET <name> ALIAS <alias> TOOLKIT <GTK|QT|WINDOWS>
#     SOURCES <files...> LIBS <public-libs...> [WIN32_LIBS <win32-public-libs...>]
#   )
function(nve_define_desktop_component_module)
  cmake_parse_arguments(_arg "" "TARGET;ALIAS;TOOLKIT" "SOURCES;LIBS;WIN32_LIBS" ${ARGN})
  if(TARGET ${_arg_TARGET})
    return()
  endif()
  get_filename_component(_repo_root "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/../.." ABSOLUTE)
  if(_arg_TOOLKIT STREQUAL "GTK")
    set(_backend_dir "${_repo_root}/packages/backends/gtk")
    set(_toolkit_libs PkgConfig::GTK4)
    set(_warn_args "")
  elseif(_arg_TOOLKIT STREQUAL "QT")
    set(_backend_dir "${_repo_root}/packages/backends/qt")
    set(_toolkit_libs Qt6::Gui)
    set(_warn_args QT_MSVC)
  elseif(_arg_TOOLKIT STREQUAL "WINDOWS")
    set(_backend_dir "${_repo_root}/packages/backends/windows")
    set(_toolkit_libs "")
    set(_warn_args "")
  else()
    message(FATAL_ERROR "nve_define_desktop_component_module: unknown TOOLKIT '${_arg_TOOLKIT}'")
  endif()

  add_library(${_arg_TARGET} STATIC ${_arg_SOURCES})
  add_library(${_arg_ALIAS} ALIAS ${_arg_TARGET})
  set_target_properties(${_arg_TARGET} PROPERTIES
    CXX_STANDARD 20
    CXX_STANDARD_REQUIRED ON
    CXX_EXTENSIONS OFF
  )
  target_compile_features(${_arg_TARGET} PUBLIC cxx_std_20)
  target_include_directories(${_arg_TARGET} PUBLIC
    "${CMAKE_CURRENT_SOURCE_DIR}/include"
    "${_backend_dir}"
    "${_repo_root}/packages/core/host-cxx/include"
  )
  target_link_libraries(${_arg_TARGET} PUBLIC ${_arg_LIBS} ${_toolkit_libs})
  if(_arg_TOOLKIT STREQUAL "WINDOWS" AND WIN32)
    target_compile_definitions(${_arg_TARGET} PRIVATE NOMINMAX WIN32_LEAN_AND_MEAN UNICODE _UNICODE)
    if(_arg_WIN32_LIBS)
      target_link_libraries(${_arg_TARGET} PUBLIC ${_arg_WIN32_LIBS})
    endif()
  endif()
  nve_set_desktop_warnings(${_arg_TARGET} ${_warn_args})
endfunction()

# Enables Objective-C/C++ on Apple hosts (required by macOS Direct-FFI OS modules).
macro(nve_enable_apple_objc_if_needed)
  if(APPLE)
    if(NOT DEFINED CMAKE_OBJC_COMPILER AND CMAKE_C_COMPILER)
      set(CMAKE_OBJC_COMPILER "${CMAKE_C_COMPILER}")
    endif()
    if(NOT DEFINED CMAKE_OBJCXX_COMPILER AND CMAKE_CXX_COMPILER)
      set(CMAKE_OBJCXX_COMPILER "${CMAKE_CXX_COMPILER}")
    endif()
    enable_language(OBJC)
    enable_language(OBJCXX)
    set(CMAKE_OBJC_STANDARD 11)
    set(CMAKE_OBJC_STANDARD_REQUIRED ON)
    set(CMAKE_OBJCXX_STANDARD 20)
    set(CMAKE_OBJCXX_STANDARD_REQUIRED ON)
  endif()
endmacro()

# Discovers GTK4 via pkg-config (`PkgConfig::GTK4`).
macro(nve_find_gtk4)
  if(NOT TARGET PkgConfig::GTK4)
    find_package(PkgConfig REQUIRED)
    pkg_check_modules(GTK4 REQUIRED IMPORTED_TARGET gtk4)
  endif()
endmacro()

# Discovers Qt 6.8+ (`Widgets`, `Svg`, optional `Quick`/`Qml`) including Homebrew split kegs.
# 6.8+: Qt SVG `feGaussianBlur` uses the SVG spec's alternating box windows (6.7.0 shifts even
# windows by 1.5 px).
macro(nve_find_qt6)
  foreach(_nve_qt_hint IN ITEMS
      "/opt/homebrew/opt/qt" "/opt/homebrew/opt/qtbase" "/opt/homebrew/opt/qtdeclarative" "/opt/homebrew/opt/qtsvg"
      "/usr/local/opt/qt" "/usr/local/opt/qtbase" "/usr/local/opt/qtdeclarative" "/usr/local/opt/qtsvg")
    if(EXISTS "${_nve_qt_hint}")
      list(APPEND CMAKE_PREFIX_PATH "${_nve_qt_hint}")
      list(APPEND QT_ADDITIONAL_PACKAGES_PREFIX_PATH "${_nve_qt_hint}")
    endif()
  endforeach()
  if(NOT TARGET Qt6::Widgets OR NOT TARGET Qt6::Svg)
    find_package(Qt6 6.8 REQUIRED COMPONENTS Widgets Svg OPTIONAL_COMPONENTS Quick Qml)
  endif()
endmacro()
