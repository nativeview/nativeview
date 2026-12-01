cmake_minimum_required(VERSION 3.24)
project(nve_video_apple LANGUAGES C CXX OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_apple_view_module(
  NAME video
  SOURCES NveAppleVideoPlayerView.mm
  FRAMEWORKS AVFoundation CoreMedia QuartzCore
)
