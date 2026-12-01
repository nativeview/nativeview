cmake_minimum_required(VERSION 3.24)
project(nve_haptics LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_os_module(
  NAME haptics
  WIN_SOURCES    windows/NveHapticsWin.cpp
  GTK_SOURCES    gtk/NveHapticsGtk.cpp
  QT_SOURCES     qt/NveHapticsQt.cpp
  QT_MAC_SOURCES qt/NveHapticsQtMac.mm
  APPLE_SOURCES  apple/NveHapticsApple.mm
  APPLE_FRAMEWORKS_IOS   UIKit
  APPLE_FRAMEWORKS_MACOS AppKit
)
