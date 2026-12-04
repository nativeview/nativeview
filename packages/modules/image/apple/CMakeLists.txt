cmake_minimum_required(VERSION 3.24)
project(nve_image_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_apple_view_module(
  NAME image
  SOURCES
    Sources/NveAppleImageCore/nve_apple_image_decoder.m
    Sources/NveAppleImageCore/nve_apple_image_core.m
    NveAppleImageCache.mm
    NveAppleImagePlugin.mm
  PUBLIC_INCLUDES
    Sources/NveAppleImageCore/include
    ../cxx/include
    ../../media-fit/cxx/include
  FRAMEWORKS CoreGraphics ImageIO QuartzCore
)
