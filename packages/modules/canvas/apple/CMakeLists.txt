cmake_minimum_required(VERSION 3.24)
project(nv_canvas_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_apple_view_module(
  NAME canvas
  SOURCES
    Sources/NativeViewCanvasAppleCore/nv_canvas_apple_core.m
    NvAppleCanvasPlugin.mm
  PUBLIC_INCLUDES
    Sources/NativeViewCanvasAppleCore/include
  FRAMEWORKS CoreGraphics QuartzCore
)
