# Shared desktop toolkit discovery and warning helpers for `packages/backends/{gtk,qt,windows}`
# and `hosts/{gtk,qt,windows}-shell` (single-sourced to avoid duplicated CMake boilerplate).

include_guard(GLOBAL)

# Sets `${out_var}` to strict compiler warning flags for desktop C++ backends and host shells.
# Pass `QT_MSVC` for Qt targets on MSVC (adds `/WX /DNOMINMAX /DWIN32_LEAN_AND_MEAN`).
function(nve_set_desktop_warnings out_var)
  cmake_parse_arguments(_arg "QT_MSVC" "" "" ${ARGN})
  if(MSVC)
    if(_arg_QT_MSVC)
      set(${out_var} /Zc:__cplusplus /utf-8 /W4 /WX /DNOMINMAX /DWIN32_LEAN_AND_MEAN PARENT_SCOPE)
    else()
      set(${out_var} /W4 /Zc:__cplusplus /utf-8 /permissive- PARENT_SCOPE)
    endif()
  else()
    set(${out_var} -Wall -Wextra -Werror PARENT_SCOPE)
  endif()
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
