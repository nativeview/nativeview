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

if(PROJECT_IS_TOP_LEVEL AND APPLE AND CMAKE_SYSTEM_NAME STREQUAL "Darwin")
  enable_testing()
  add_executable(nv_shader_apple_motion Tests/motion.mm)
  set_target_properties(nv_shader_apple_motion PROPERTIES OBJCXX_STANDARD 20 OBJCXX_STANDARD_REQUIRED ON)
  target_compile_options(nv_shader_apple_motion PRIVATE -fobjc-arc)
  target_link_libraries(nv_shader_apple_motion PRIVATE nv::shader_apple)
  add_test(NAME nv_shader_apple_motion COMMAND nv_shader_apple_motion)
endif()
