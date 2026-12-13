cmake_minimum_required(VERSION 3.24)
project(nv_svg_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_apple_view_module(
  NAME svg
  SOURCES
    Sources/NativeViewSvgAppleCore/core.mm
    Plugin.mm
  PUBLIC_INCLUDES
    Sources/NativeViewSvgAppleCore/include
  FRAMEWORKS CoreGraphics QuartzCore
  WEAK_FRAMEWORKS CoreImage
)
