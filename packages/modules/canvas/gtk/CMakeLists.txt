cmake_minimum_required(VERSION 3.24)
project(nv_canvas_gtk LANGUAGES C CXX)

if(NOT TARGET nv_canvas_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_gtk4()
  nv_define_desktop_component_module(
    TARGET nv_canvas_gtk ALIAS nv::canvas_gtk TOOLKIT GTK
    SOURCES Core.cpp Widget.cpp LIBS nv::canvas_cxx
  )
endif()
