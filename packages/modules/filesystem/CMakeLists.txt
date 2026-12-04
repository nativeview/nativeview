cmake_minimum_required(VERSION 3.24)
project(nativeview_filesystem LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_os_module(
  NAME filesystem
  WIN_SOURCES            windows/nv_filesystem_win_core.c windows/NvFilesystemWin.cpp
  WIN_LIBS               shell32 ole32 uuid user32
  LINUX_SOURCES          linux/nv_filesystem_linux_core.c linux/NvFilesystemLinux.cpp
  LINUX_GIO_DEFINE       NV_FILESYSTEM_LINUX_HAS_GIO
  GTK_SOURCES            gtk/NvFilesystemGtk.cpp
  QT_SOURCES             qt/NvFilesystemQt.cpp
  APPLE_SOURCES          apple/Sources/NativeViewFilesystemAppleCore/nv_filesystem_apple_core.m apple/NativeViewFilesystemApple.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NativeViewFilesystemAppleCore/include
  APPLE_FRAMEWORKS       UniformTypeIdentifiers
  APPLE_FRAMEWORKS_IOS   UIKit
  APPLE_FRAMEWORKS_MACOS AppKit
)
