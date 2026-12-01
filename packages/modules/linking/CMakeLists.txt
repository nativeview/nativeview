cmake_minimum_required(VERSION 3.24)
project(nve_linking LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_os_module(
  NAME linking
  WIN_SOURCES            windows/nve_linking_win_core.c windows/NveLinkingWin.cpp
  WIN_LIBS               shell32 shlwapi ole32
  LINUX_SOURCES          linux/nve_linking_linux_core.c linux/NveLinkingLinux.cpp
  LINUX_GIO_DEFINE       NVE_LINKING_LINUX_HAS_GIO
  APPLE_SOURCES          apple/Sources/NveLinkingAppleCore/nve_linking_apple_core.m apple/NveLinkingApple.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NveLinkingAppleCore/include
  APPLE_FRAMEWORKS_IOS   UIKit
  APPLE_FRAMEWORKS_MACOS AppKit
)
