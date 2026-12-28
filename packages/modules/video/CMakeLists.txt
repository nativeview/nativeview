cmake_minimum_required(VERSION 3.24)
project(nativeview_video LANGUAGES C CXX)
if(APPLE)
  enable_language(OBJC OBJCXX)
endif()

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_os_module(
  NAME video
  AUTOREGISTER
  APPLE_SOURCES
    apple/Sources/NativeViewVideoAppleCore/core.m
    apple/Sources/NativeViewVideoAppleCore/session.m
    apple/Core.mm
  APPLE_PRIVATE_INCLUDES
    apple/Sources/NativeViewVideoAppleCore/include
    ../media-fit/cxx/include
  APPLE_FRAMEWORKS       QuartzCore
  APPLE_WEAK_FRAMEWORKS  AVFoundation AVKit CoreMedia
  APPLE_FRAMEWORKS_IOS   UIKit
  APPLE_FRAMEWORKS_MACOS AppKit
)
