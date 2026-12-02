cmake_minimum_required(VERSION 3.24)
project(nve_video LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_os_module(
  NAME video
  APPLE_SOURCES
    apple/Sources/NveVideoAppleCore/nve_video_apple_core.m
    apple/Sources/NveVideoAppleCore/nve_video_apple_session.m
    apple/NveVideoApple.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NveVideoAppleCore/include
  APPLE_FRAMEWORKS       AVFoundation CoreMedia QuartzCore
  APPLE_FRAMEWORKS_IOS   UIKit
  APPLE_FRAMEWORKS_MACOS AppKit
)
