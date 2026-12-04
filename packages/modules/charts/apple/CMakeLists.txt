cmake_minimum_required(VERSION 3.24)
project(nve_charts_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_apple_view_module(
  NAME charts
  SOURCES
    NveAppleChartsPlugin.mm
    NveAppleChartsRenderer.mm
  FRAMEWORKS CoreGraphics CoreText QuartzCore
)
