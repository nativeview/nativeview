cmake_minimum_required(VERSION 3.24)
project(nv_time_picker_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_apple_view_module(
  NAME time_picker
  CAP_DIR time-picker
  SOURCES
    Plugin.mm
  FRAMEWORKS CoreGraphics QuartzCore
)
