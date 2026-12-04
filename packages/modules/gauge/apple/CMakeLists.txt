cmake_minimum_required(VERSION 3.24)
project(nv_gauge_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_apple_view_module(
  NAME gauge
  SOURCES
    NvAppleGaugePlugin.mm
  FRAMEWORKS CoreGraphics CoreText QuartzCore
)
