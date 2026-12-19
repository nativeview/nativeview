cmake_minimum_required(VERSION 3.24)
project(nativeview_haptics LANGUAGES C CXX)
if(APPLE)
  enable_language(OBJC OBJCXX)
endif()

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_os_module(
  NAME haptics
  AUTOREGISTER
  WIN_SOURCES            windows/core.c windows/Core.cpp
  APPLE_SOURCES          apple/Sources/NativeViewHapticsAppleCore/core.m apple/Core.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NativeViewHapticsAppleCore/include
  APPLE_FRAMEWORKS_IOS   UIKit
  APPLE_FRAMEWORKS_MACOS AppKit
)
