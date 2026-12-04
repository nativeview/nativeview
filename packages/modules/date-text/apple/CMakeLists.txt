cmake_minimum_required(VERSION 3.24)
project(nve_date_text_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_apple_view_module(
  NAME date_text
  CAP_DIR date-text
  SOURCES
    NveAppleDateTextPlugin.mm
  FRAMEWORKS CoreGraphics CoreText QuartzCore
)
