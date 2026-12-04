cmake_minimum_required(VERSION 3.24)
project(nv_image_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_apple_view_module(
  NAME image
  SOURCES
    Sources/NativeViewAppleImageCore/nv_apple_image_decoder.m
    Sources/NativeViewAppleImageCore/nv_apple_image_core.m
    NvAppleImageCache.mm
    NvAppleImagePlugin.mm
  PUBLIC_INCLUDES
    Sources/NativeViewAppleImageCore/include
    ../cxx/include
    ../../media-fit/cxx/include
    ../../assets/cxx/include
  FRAMEWORKS CoreGraphics ImageIO QuartzCore
)
