cmake_minimum_required(VERSION 3.24)
project(nv_gpu_canvas_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")

if(NOT TARGET nv::gpu_canvas_host)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/.." "${CMAKE_CURRENT_BINARY_DIR}/gpu_canvas_core")
endif()

nv_define_apple_view_module(
  NAME gpu_canvas
  CAP_DIR gpu-canvas
  SOURCES Plugin.mm
  FRAMEWORKS CoreGraphics IOSurface QuartzCore
)
target_link_libraries(nv_gpu_canvas_apple PUBLIC nv::gpu_canvas_host)
