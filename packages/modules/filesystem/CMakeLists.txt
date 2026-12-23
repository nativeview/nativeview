cmake_minimum_required(VERSION 3.24)
project(nativeview_filesystem LANGUAGES C CXX)
if(APPLE)
  enable_language(OBJC OBJCXX)
endif()

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_os_module(
  NAME filesystem
  AUTOREGISTER
  WIN_SOURCES            windows/core.c windows/paths.c windows/Core.cpp
  WIN_LIBS               shell32 ole32 uuid user32
  LINUX_SOURCES          linux/core.c linux/paths.c linux/Core.cpp
  LINUX_GIO_DEFINE       NV_FILESYSTEM_LINUX_HAS_GIO
  GTK_SOURCES            gtk/Core.cpp
  QT_SOURCES             qt/Core.cpp
  APPLE_SOURCES          apple/Sources/NativeViewFilesystemAppleCore/core.m
                         apple/Sources/NativeViewFilesystemAppleCore/dialogs.m
                         apple/Sources/NativeViewFilesystemAppleCore/io.m
                         apple/Core.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NativeViewFilesystemAppleCore/include
  APPLE_WEAK_FRAMEWORKS  UniformTypeIdentifiers
  APPLE_FRAMEWORKS_IOS   UIKit
  APPLE_FRAMEWORKS_MACOS AppKit
)
