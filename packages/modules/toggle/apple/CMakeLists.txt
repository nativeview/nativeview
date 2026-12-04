cmake_minimum_required(VERSION 3.24)
project(nve_toggle_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_apple_view_module(
  NAME toggle
  SOURCES
    NveAppleTogglePlugin.mm
  FRAMEWORKS CoreGraphics QuartzCore
)
