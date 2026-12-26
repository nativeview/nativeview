cmake_minimum_required(VERSION 3.24)
project(nv_shader_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")

if(NOT TARGET nv::shader_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_shader_cxx")
endif()

nv_define_apple_view_module(
  NAME shader
  SOURCES Plugin.mm Metal.mm
  FRAMEWORKS CoreGraphics QuartzCore Metal
)

if(TARGET nv_shader_apple)
  target_link_libraries(nv_shader_apple PUBLIC nv::shader_cxx)
endif()
