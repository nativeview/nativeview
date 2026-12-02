cmake_minimum_required(VERSION 3.24)
project(nve_webview_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_apple_view_module(
  NAME webview
  SOURCES
    Sources/NveWebViewAppleCore/nve_webview_apple_core.m
    NveAppleWebView.mm
  PUBLIC_INCLUDES
    Sources/NveWebViewAppleCore/include
  FRAMEWORKS WebKit
)
