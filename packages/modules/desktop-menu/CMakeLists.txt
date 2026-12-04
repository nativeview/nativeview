cmake_minimum_required(VERSION 3.24)
project(nve_desktop_menu LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_os_module(
  NAME desktop_menu
  WIN_SOURCES            windows/nve_desktop_menu_win_core.c windows/NveDesktopMenuWin.cpp
  WIN_LIBS               user32 gdi32 shell32
  LINUX_SOURCES          linux/nve_desktop_menu_linux_sni_core.c
  LINUX_GIO_DEFINE       NVE_DESKTOP_MENU_LINUX_HAS_GIO
  GTK_SOURCES            gtk/NveDesktopMenuGtk.cpp
  QT_SOURCES             qt/NveDesktopMenuQt.cpp
  APPLE_SOURCES          apple/Sources/NveDesktopMenuAppleCore/nve_desktop_menu_apple_core.m apple/NveDesktopMenuApple.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NveDesktopMenuAppleCore/include
  APPLE_FRAMEWORKS_MACOS AppKit
)

if(TARGET nve_desktop_menu_gtk AND TARGET nve_desktop_menu_linux)
  target_link_libraries(nve_desktop_menu_gtk PRIVATE nve::desktop_menu_linux)
endif()

if(APPLE AND NOT IOS AND TARGET nve_desktop_menu_apple)
  target_sources(nve_desktop_menu_apple PRIVATE qt/NveQtAppleWindow.mm)
  set_source_files_properties(qt/NveQtAppleWindow.mm PROPERTIES COMPILE_FLAGS "-fobjc-arc")
endif()
