cmake_minimum_required(VERSION 3.24)
project(nativeview_share LANGUAGES C CXX)
if(APPLE)
  enable_language(OBJC OBJCXX)
endif()

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_os_module(
  NAME share
  AUTOREGISTER
  WIN_SOURCES   windows/core.c windows/Core.cpp
  WIN_LIBS      ole32 shell32 user32 kernel32
  LINUX_SOURCES linux/core.c linux/Core.cpp
  LINUX_GIO_DEFINE NV_SHARE_LINUX_HAS_GIO
  APPLE_SOURCES apple/Sources/NativeViewShareAppleCore/core.m apple/Core.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NativeViewShareAppleCore/include
  APPLE_FRAMEWORKS Foundation
  APPLE_FRAMEWORKS_MACOS AppKit
  APPLE_FRAMEWORKS_IOS UIKit
)

if(PROJECT_IS_TOP_LEVEL)
  enable_testing()
  nv_add_module_test(nv_share_host_helpers_test SOURCES cxx/tests/host_helpers.cpp LIBS nv::share_cxx)
endif()
