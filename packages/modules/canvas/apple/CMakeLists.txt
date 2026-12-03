cmake_minimum_required(VERSION 3.24)
project(nve_canvas_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_apple_view_module(
  NAME canvas
  SOURCES
    Sources/NveCanvasAppleCore/nve_canvas_apple_core.m
    NveAppleCanvasPlugin.mm
  PUBLIC_INCLUDES
    Sources/NveCanvasAppleCore/include
  FRAMEWORKS CoreGraphics QuartzCore
)
