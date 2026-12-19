cmake_minimum_required(VERSION 3.24)
project(nv_lottie_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_apple_view_module(
  NAME lottie
  SOURCES
    Sources/NativeViewLottieAppleCore/core.mm
    PlayerView.mm
  PUBLIC_INCLUDES
    Sources/NativeViewLottieAppleCore/include
  FRAMEWORKS CoreGraphics QuartzCore CoreVideo
)
