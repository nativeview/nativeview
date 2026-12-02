cmake_minimum_required(VERSION 3.24)
project(nve_blur_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_apple_view_module(
  NAME blur
  SOURCES
    Sources/NveBlurAppleCore/nve_blur_apple_core.m
    NveAppleBlurSurfaceView.mm
  PUBLIC_INCLUDES
    Sources/NveBlurAppleCore/include
  FRAMEWORKS QuartzCore
)
