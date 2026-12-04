cmake_minimum_required(VERSION 3.24)
project(nv_charts_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_apple_view_module(
  NAME charts
  SOURCES
    NvAppleChartsPlugin.mm
    NvAppleChartsRenderer.mm
  FRAMEWORKS CoreGraphics CoreText QuartzCore
)
