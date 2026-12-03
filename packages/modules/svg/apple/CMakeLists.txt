cmake_minimum_required(VERSION 3.24)
project(nve_svg_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_apple_view_module(
  NAME svg
  SOURCES
    Sources/NveSvgAppleCore/nve_svg_apple_core.m
    NveAppleSvgPlugin.mm
  PUBLIC_INCLUDES
    Sources/NveSvgAppleCore/include
  FRAMEWORKS CoreGraphics QuartzCore
)
