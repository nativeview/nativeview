cmake_minimum_required(VERSION 3.24)
project(nativeview_linking LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_os_module(
  NAME linking
  WIN_SOURCES            windows/core.c windows/NvLinkingWin.cpp
  WIN_LIBS               shell32 shlwapi ole32
  LINUX_SOURCES          linux/core.c linux/NvLinkingLinux.cpp
  LINUX_GIO_DEFINE       NV_LINKING_LINUX_HAS_GIO
  APPLE_SOURCES          apple/Sources/NativeViewLinkingAppleCore/core.m apple/NativeViewLinkingApple.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NativeViewLinkingAppleCore/include
  APPLE_FRAMEWORKS_IOS   UIKit
  APPLE_FRAMEWORKS_MACOS AppKit
)
