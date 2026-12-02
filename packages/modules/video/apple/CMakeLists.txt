cmake_minimum_required(VERSION 3.24)
project(nve_video_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_apple_view_module(
  NAME video
  SOURCES
    Sources/NveVideoAppleCore/nve_video_apple_core.m
    NveAppleVideoPlayerView.mm
  PUBLIC_INCLUDES
    Sources/NveVideoAppleCore/include
  FRAMEWORKS AVFoundation CoreMedia QuartzCore
)
