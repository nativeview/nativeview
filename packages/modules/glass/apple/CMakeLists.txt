cmake_minimum_required(VERSION 3.24)
project(nv_glass_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_apple_view_module(
  NAME glass
  SOURCES
    Sources/NativeViewGlassAppleCore/core.m
    SurfaceView.mm
  PUBLIC_INCLUDES
    Sources/NativeViewGlassAppleCore/include
    ../cxx/include
  FRAMEWORKS QuartzCore
)
