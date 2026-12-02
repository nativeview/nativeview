cmake_minimum_required(VERSION 3.24)
project(nve_camera LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_cxx_abi_target(NAME camera)

get_property(_nve_cam_langs GLOBAL PROPERTY ENABLED_LANGUAGES)
if(APPLE AND "OBJC" IN_LIST _nve_cam_langs AND NOT TARGET nve_camera_apple_core)
  add_library(nve_camera_apple_core STATIC EXCLUDE_FROM_ALL
    apple/Sources/NveCameraAppleCore/nve_camera_apple_ops.m
    apple/Sources/NveCameraAppleCore/nve_camera_apple_discovery.m
    apple/Sources/NveCameraAppleCore/nve_camera_apple_format.m
    apple/Sources/NveCameraAppleCore/nve_camera_apple_session.m
    apple/Sources/NveCameraAppleCore/nve_camera_apple_controls.m
    apple/Sources/NveCameraAppleCore/nve_camera_apple_preview.m
    apple/Sources/NveCameraAppleCore/nve_camera_apple_photo.m
    apple/Sources/NveCameraAppleCore/nve_camera_apple_recorder.m
    apple/Sources/NveCameraAppleCore/nve_camera_apple_recorder_api.m
    apple/Sources/NveCameraAppleCore/nve_camera_apple_frame.m
  )
  add_library(nve::camera_apple_core ALIAS nve_camera_apple_core)
  set_target_properties(nve_camera_apple_core PROPERTIES
    OBJC_STANDARD 11
    OBJC_STANDARD_REQUIRED ON
    AUTOMOC OFF
  )
  target_include_directories(nve_camera_apple_core
    PUBLIC
      "${CMAKE_CURRENT_SOURCE_DIR}/apple"
      "${CMAKE_CURRENT_SOURCE_DIR}/apple/Sources/NveCameraAppleCore/include"
    PRIVATE
      "${CMAKE_CURRENT_SOURCE_DIR}/apple/Sources/NveCameraAppleCore"
  )
  target_compile_options(nve_camera_apple_core PRIVATE -fobjc-arc -Wall -Wextra -Werror)
  target_link_libraries(nve_camera_apple_core PUBLIC
    nve::camera_cxx
    "-framework Foundation"
    "-framework AVFoundation"
    "-framework CoreMedia"
    "-framework CoreVideo"
    "-framework ImageIO"
    "-framework QuartzCore"
    "-framework VideoToolbox"
  )
  if(IOS)
    target_link_libraries(nve_camera_apple_core PUBLIC "-framework UIKit")
  else()
    target_link_libraries(nve_camera_apple_core PUBLIC "-framework AppKit")
  endif()
endif()
