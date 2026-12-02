cmake_minimum_required(VERSION 3.24)
project(nve_webview_view_apple LANGUAGES C CXX OBJC OBJCXX)

set(NVE_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../..")

include("${NVE_REPO_ROOT}/cxx/cmake/NveModuleCxx.cmake")

if(NOT TARGET nve::webview_apple)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/.." "${CMAKE_CURRENT_BINARY_DIR}/webview_core")
endif()

nve_define_apple_view_module(
  NAME webview_view
  CAP_DIR webview
  SOURCES
    NveAppleWebView.mm
  PUBLIC_INCLUDES
    Sources/NveWebViewAppleCore/include
  FRAMEWORKS WebKit
)

target_link_libraries(nve_webview_view_apple PUBLIC nve::webview_apple)
