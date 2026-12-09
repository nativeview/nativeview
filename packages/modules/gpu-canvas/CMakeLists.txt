cmake_minimum_required(VERSION 3.24)
project(nativeview_gpu_canvas LANGUAGES C CXX)

if(NOT TARGET nv::gpu_canvas_host)
  add_subdirectory(cxx "${CMAKE_CURRENT_BINARY_DIR}/cxx")
endif()
