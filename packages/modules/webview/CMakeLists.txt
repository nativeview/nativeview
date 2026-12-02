cmake_minimum_required(VERSION 3.24)
project(nve_webview LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_os_module(
  NAME webview
  APPLE_SOURCES
    apple/Sources/NveWebViewAppleCore/nve_webview_apple_core.m
    apple/Sources/NveWebViewAppleCore/nve_webview_apple_ops.m
    apple/NveWebViewApple.mm
  APPLE_PRIVATE_INCLUDES
    apple/Sources/NveWebViewAppleCore/include
  APPLE_FRAMEWORKS       WebKit
  APPLE_FRAMEWORKS_IOS   UIKit
  APPLE_FRAMEWORKS_MACOS AppKit
)
