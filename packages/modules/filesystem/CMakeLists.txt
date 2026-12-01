cmake_minimum_required(VERSION 3.24)
project(nve_filesystem LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_os_module(
  NAME filesystem
  WIN_SOURCES            windows/nve_filesystem_win_core.c windows/NveFilesystemWin.cpp
  WIN_LIBS               shell32 ole32 uuid user32
  LINUX_SOURCES          linux/nve_filesystem_linux_core.c linux/NveFilesystemLinux.cpp
  LINUX_GIO_DEFINE       NVE_FILESYSTEM_LINUX_HAS_GIO
  GTK_SOURCES            gtk/NveFilesystemGtk.cpp
  QT_SOURCES             qt/NveFilesystemQt.cpp
  APPLE_SOURCES          apple/Sources/NveFilesystemAppleCore/nve_filesystem_apple_core.m apple/NveFilesystemApple.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NveFilesystemAppleCore/include
  APPLE_FRAMEWORKS       UniformTypeIdentifiers
  APPLE_FRAMEWORKS_IOS   UIKit
  APPLE_FRAMEWORKS_MACOS AppKit
)
