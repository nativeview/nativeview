cmake_minimum_required(VERSION 3.24)
project(nv_blur_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_apple_view_module(
  NAME blur
  SOURCES
    Sources/NativeViewBlurAppleCore/nv_blur_apple_core.m
    NvAppleBlurSurfaceView.mm
  PUBLIC_INCLUDES
    Sources/NativeViewBlurAppleCore/include
  FRAMEWORKS QuartzCore
)
