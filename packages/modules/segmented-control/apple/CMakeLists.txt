cmake_minimum_required(VERSION 3.24)
project(nv_segmented_control_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_apple_view_module(
  NAME segmented_control
  CAP_DIR segmented-control
  SOURCES
    Plugin.mm
  FRAMEWORKS CoreGraphics QuartzCore
)
