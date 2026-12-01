cmake_minimum_required(VERSION 3.24)
project(nve_filesystem LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_os_module(
  NAME filesystem
  WIN_SOURCES   windows/NveFilesystemWin.cpp
  WIN_LIBS      shell32 ole32 uuid user32
  GTK_SOURCES   gtk/NveFilesystemGtk.cpp
  QT_SOURCES    qt/NveFilesystemQt.cpp
  APPLE_SOURCES apple/NveFilesystemApple.mm
  APPLE_FRAMEWORKS       UniformTypeIdentifiers
  APPLE_FRAMEWORKS_IOS   UIKit
  APPLE_FRAMEWORKS_MACOS AppKit
)
