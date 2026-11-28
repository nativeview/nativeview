cmake_minimum_required(VERSION 3.24)
project(nve_video_apple LANGUAGES C CXX OBJCXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_OBJCXX_STANDARD 20)
set(CMAKE_OBJCXX_STANDARD_REQUIRED ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

set(NVE_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../..")
set(NVE_APPLE_COMMON_DIR "${NVE_REPO_ROOT}/hosts/apple-common")

include("${NVE_REPO_ROOT}/cxx/cmake/NveCodegen.cmake")
nve_ensure_abi_codegen()

if(NOT TARGET nve_host_cxx)
  add_subdirectory("${NVE_REPO_ROOT}/packages/core/host-cxx" "${CMAKE_CURRENT_BINARY_DIR}/nve_host_cxx")
endif()

add_library(nve_video_apple STATIC
  NveAppleVideoPlayerView.mm
)
add_library(nve::video_apple ALIAS nve_video_apple)

target_include_directories(nve_video_apple
  PUBLIC
    "${CMAKE_CURRENT_SOURCE_DIR}"
    "${NVE_REPO_ROOT}/packages/modules/video/cxx/include"
    "${NVE_APPLE_COMMON_DIR}"
)
target_compile_options(nve_video_apple PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nve_video_apple
  PUBLIC
    nve::host_cxx
    "-framework AVFoundation"
    "-framework CoreMedia"
    "-framework Foundation"
    "-framework QuartzCore"
)

if(APPLE AND NOT IOS)
  target_link_libraries(nve_video_apple PUBLIC "-framework Cocoa")
endif()
