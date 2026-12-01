cmake_minimum_required(VERSION 3.24)
project(nve_haptics LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_os_module(
  NAME haptics
  APPLE_SOURCES          apple/Sources/NveHapticsAppleCore/nve_haptics_apple_core.m apple/NveHapticsApple.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NveHapticsAppleCore/include
  APPLE_FRAMEWORKS_IOS   UIKit
  APPLE_FRAMEWORKS_MACOS AppKit
)
