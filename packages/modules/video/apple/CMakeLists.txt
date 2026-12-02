cmake_minimum_required(VERSION 3.24)
project(nve_video_view_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")

if(NOT TARGET nve::video_apple)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/.." "${CMAKE_CURRENT_BINARY_DIR}/video_core")
endif()

nve_define_apple_view_module(
  NAME video_view
  CAP_DIR video
  SOURCES NveAppleVideoPlayerView.mm
  PUBLIC_INCLUDES Sources/NveVideoAppleCore/include
  FRAMEWORKS AVFoundation CoreMedia QuartzCore
)
target_link_libraries(nve_video_view_apple PUBLIC nve::video_apple)
