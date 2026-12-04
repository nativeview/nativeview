cmake_minimum_required(VERSION 3.24)
project(nv_webview_view_apple LANGUAGES C CXX OBJC OBJCXX)

set(NV_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../..")

include("${NV_REPO_ROOT}/cxx/cmake/NvModuleCxx.cmake")

if(NOT TARGET nv::webview_apple)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/.." "${CMAKE_CURRENT_BINARY_DIR}/webview_core")
endif()

nv_define_apple_view_module(
  NAME webview_view
  CAP_DIR webview
  SOURCES
    NvAppleWebView.mm
  PUBLIC_INCLUDES
    Sources/NativeViewWebViewAppleCore/include
  FRAMEWORKS WebKit
)

target_link_libraries(nv_webview_view_apple PUBLIC nv::webview_apple)
