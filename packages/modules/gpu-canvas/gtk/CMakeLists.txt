cmake_minimum_required(VERSION 3.24)
project(nv_gpu_canvas_gtk LANGUAGES C CXX)

if(NOT TARGET nv_gpu_canvas_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_gtk4()

  if(NOT TARGET nv::gpu_canvas_host)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/.." "${CMAKE_BINARY_DIR}/nv_gpu_canvas_core")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_gpu_canvas_gtk ALIAS nv::gpu_canvas_gtk TOOLKIT GTK
    SOURCES Component.cpp LIBS nv::gpu_canvas_host
  )
endif()
