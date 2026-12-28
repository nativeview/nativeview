cmake_minimum_required(VERSION 3.24)
project(nativeview_webview LANGUAGES C CXX)
if(APPLE)
  enable_language(OBJC OBJCXX)
endif()

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_os_module(
  NAME webview
  AUTOREGISTER
  APPLE_SOURCES
    apple/Sources/NativeViewWebViewAppleCore/core.m
    apple/Sources/NativeViewWebViewAppleCore/ops.m
    apple/Host.mm
  APPLE_PRIVATE_INCLUDES
    apple/Sources/NativeViewWebViewAppleCore/include
  APPLE_WEAK_FRAMEWORKS  WebKit Network
  APPLE_FRAMEWORKS_IOS   UIKit
  APPLE_FRAMEWORKS_MACOS AppKit
)
