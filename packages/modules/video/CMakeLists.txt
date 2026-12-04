cmake_minimum_required(VERSION 3.24)
project(nativeview_video LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_os_module(
  NAME video
  APPLE_SOURCES
    apple/Sources/NativeViewVideoAppleCore/nv_video_apple_core.m
    apple/Sources/NativeViewVideoAppleCore/nv_video_apple_session.m
    apple/NativeViewVideoApple.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NativeViewVideoAppleCore/include
  APPLE_FRAMEWORKS       AVFoundation CoreMedia QuartzCore
  APPLE_FRAMEWORKS_IOS   UIKit
  APPLE_FRAMEWORKS_MACOS AppKit
)
