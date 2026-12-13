cmake_minimum_required(VERSION 3.24)
project(nv_video_view_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")

if(NOT TARGET nv::video_apple)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/.." "${CMAKE_CURRENT_BINARY_DIR}/video_core")
endif()

nv_define_apple_view_module(
  NAME video_view
  CAP_DIR video
  SOURCES PlayerView.mm
  PUBLIC_INCLUDES Sources/NativeViewVideoAppleCore/include
  FRAMEWORKS QuartzCore
  WEAK_FRAMEWORKS AVFoundation CoreMedia
)
target_link_libraries(nv_video_view_apple PUBLIC nv::video_apple)
