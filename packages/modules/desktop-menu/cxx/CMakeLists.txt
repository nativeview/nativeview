cmake_minimum_required(VERSION 3.24)
project(nve_desktop_menu_cxx LANGUAGES C CXX)

# Native Direct-FFI C++20 / ObjC++ leaves for `packages/modules/desktop-menu`
# (`NVE_MOD_DESKTOP_MENU_SERVICE_ID = 0x0017`, zero GTK3 / muda / tray-icon).
set(NVE_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../..")

include("${NVE_REPO_ROOT}/cxx/cmake/NveCodegen.cmake")
nve_ensure_abi_codegen()

if(NOT TARGET nve::host_cxx)
  add_subdirectory("${NVE_REPO_ROOT}/packages/core/host-cxx" "${CMAKE_CURRENT_BINARY_DIR}/nve_host_cxx")
endif()

if(NOT TARGET nve_desktop_menu_cxx)
  add_library(nve_desktop_menu_cxx INTERFACE)
  add_library(nve::desktop_menu_cxx ALIAS nve_desktop_menu_cxx)
  target_include_directories(nve_desktop_menu_cxx INTERFACE "${CMAKE_CURRENT_SOURCE_DIR}/include")
  target_link_libraries(nve_desktop_menu_cxx INTERFACE nve::host_cxx)
endif()

if(MSVC)
  set(_nve_dm_warnings /W4 /WX /Zc:__cplusplus /utf-8 /permissive-)
else()
  set(_nve_dm_warnings -Wall -Wextra -Werror)
endif()

# Portable + Win32 leaf (`HMENU` / `PostMessageW` -> `TrackPopupMenuEx` / `CreateAcceleratorTableW` / `Shell_NotifyIconW`).
if(NOT TARGET nve_desktop_menu_win)
  add_library(nve_desktop_menu_win STATIC EXCLUDE_FROM_ALL windows/NveDesktopMenuWin.cpp)
  add_library(nve::desktop_menu_win ALIAS nve_desktop_menu_win)
  set_target_properties(nve_desktop_menu_win PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON AUTOMOC OFF)
  target_include_directories(nve_desktop_menu_win PUBLIC
    "${CMAKE_CURRENT_SOURCE_DIR}"
    "${CMAKE_CURRENT_SOURCE_DIR}/windows")
  target_compile_options(nve_desktop_menu_win PRIVATE ${_nve_dm_warnings})
  target_link_libraries(nve_desktop_menu_win PUBLIC nve::desktop_menu_cxx)
  if(WIN32)
    target_compile_definitions(nve_desktop_menu_win PRIVATE NOMINMAX WIN32_LEAN_AND_MEAN UNICODE _UNICODE)
    target_link_libraries(nve_desktop_menu_win PUBLIC user32 gdi32 shell32)
  endif()
endif()

# Apple leaf (`NSMenu` / non-blocking `popUpMenuPositioningItem` / `NSStatusItem` on macOS;
# honest all-false capabilities on iOS so `nve_add_apple_os_modules()` stays uniform across Apple hosts).
get_property(_nve_enabled_langs GLOBAL PROPERTY ENABLED_LANGUAGES)
if(APPLE AND "OBJCXX" IN_LIST _nve_enabled_langs AND NOT TARGET nve_desktop_menu_apple)
  add_library(nve_desktop_menu_apple STATIC EXCLUDE_FROM_ALL apple/NveDesktopMenuApple.mm)
  add_library(nve::desktop_menu_apple ALIAS nve_desktop_menu_apple)
  set_target_properties(nve_desktop_menu_apple PROPERTIES OBJCXX_STANDARD 20 OBJCXX_STANDARD_REQUIRED ON AUTOMOC OFF)
  target_include_directories(nve_desktop_menu_apple PUBLIC
    "${CMAKE_CURRENT_SOURCE_DIR}"
    "${CMAKE_CURRENT_SOURCE_DIR}/apple")
  target_compile_options(nve_desktop_menu_apple PRIVATE -fobjc-arc ${_nve_dm_warnings})
  target_link_libraries(nve_desktop_menu_apple PUBLIC nve::desktop_menu_cxx "-framework Foundation")
  if(NOT IOS)
    target_link_libraries(nve_desktop_menu_apple PUBLIC "-framework AppKit")
  endif()
endif()

# Pure GTK4 leaf (`GMenu` + `GSimpleAction` + `GtkPopoverMenu` + `GDBus` SNI; ZERO GTK3).
if(TARGET PkgConfig::GTK4 AND NOT TARGET nve_desktop_menu_gtk)
  add_library(nve_desktop_menu_gtk STATIC EXCLUDE_FROM_ALL
    gtk/NveDesktopMenuGtk.cpp
    gtk/NveDesktopMenuGtkSni.cpp)
  add_library(nve::desktop_menu_gtk ALIAS nve_desktop_menu_gtk)
  set_target_properties(nve_desktop_menu_gtk PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON AUTOMOC OFF)
  target_include_directories(nve_desktop_menu_gtk PUBLIC
    "${CMAKE_CURRENT_SOURCE_DIR}"
    "${CMAKE_CURRENT_SOURCE_DIR}/gtk"
    "${NVE_REPO_ROOT}/cxx/include")
  target_compile_options(nve_desktop_menu_gtk PRIVATE ${_nve_dm_warnings})
  target_link_libraries(nve_desktop_menu_gtk PUBLIC nve::desktop_menu_cxx PkgConfig::GTK4)
endif()

# Qt 6 Widgets leaf (`QMenuBar` + non-blocking `QMenu::popup` + `QSystemTrayIcon`, `QT_NO_KEYWORDS` clean).
if(TARGET Qt6::Widgets AND NOT TARGET nve_desktop_menu_qt)
  add_library(nve_desktop_menu_qt STATIC EXCLUDE_FROM_ALL qt/NveDesktopMenuQt.cpp)
  add_library(nve::desktop_menu_qt ALIAS nve_desktop_menu_qt)
  set_target_properties(nve_desktop_menu_qt PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON AUTOMOC OFF)
  target_include_directories(nve_desktop_menu_qt PUBLIC
    "${CMAKE_CURRENT_SOURCE_DIR}"
    "${CMAKE_CURRENT_SOURCE_DIR}/qt"
    "${NVE_REPO_ROOT}/cxx/include")
  target_compile_definitions(nve_desktop_menu_qt PRIVATE QT_NO_KEYWORDS)
  target_compile_options(nve_desktop_menu_qt PRIVATE ${_nve_dm_warnings})
  target_link_libraries(nve_desktop_menu_qt PUBLIC nve::desktop_menu_cxx Qt6::Widgets)
endif()
