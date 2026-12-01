cmake_minimum_required(VERSION 3.24)
project(nve_desktop_menu LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_os_module(
  NAME desktop_menu
  WIN_SOURCES   windows/NveDesktopMenuWin.cpp
  WIN_LIBS      user32 gdi32 shell32
  GTK_SOURCES   gtk/NveDesktopMenuGtk.cpp gtk/NveDesktopMenuGtkSni.cpp
  QT_SOURCES    qt/NveDesktopMenuQt.cpp
  APPLE_SOURCES apple/NveDesktopMenuApple.mm
  APPLE_FRAMEWORKS_MACOS AppKit
)
