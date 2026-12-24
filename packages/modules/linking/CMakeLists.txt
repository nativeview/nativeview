cmake_minimum_required(VERSION 3.24)
project(nativeview_linking LANGUAGES C CXX)
if(APPLE)
  enable_language(OBJC OBJCXX)
endif()

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_os_module(
  NAME linking
  AUTOREGISTER
  WIN_SOURCES            windows/core.c windows/Core.cpp
  WIN_LIBS               advapi32 shell32 shlwapi ole32 user32
  LINUX_SOURCES          linux/core.c linux/Core.cpp
  LINUX_GIO_DEFINE       NV_LINKING_LINUX_HAS_GIO
  APPLE_SOURCES          apple/Sources/NativeViewLinkingAppleCore/core.m apple/Core.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NativeViewLinkingAppleCore/include
  APPLE_FRAMEWORKS_IOS   UIKit StoreKit
  APPLE_FRAMEWORKS_MACOS AppKit
)
