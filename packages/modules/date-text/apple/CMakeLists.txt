cmake_minimum_required(VERSION 3.24)
project(nv_date_text_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_apple_view_module(
  NAME date_text
  CAP_DIR date-text
  SOURCES
    NvAppleDateTextPlugin.mm
  FRAMEWORKS CoreGraphics CoreText QuartzCore
)
