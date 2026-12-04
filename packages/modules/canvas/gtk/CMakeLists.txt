cmake_minimum_required(VERSION 3.24)
project(nve_canvas_gtk LANGUAGES C CXX)

if(NOT TARGET nve_canvas_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
  nve_find_gtk4()
  nve_define_desktop_component_module(
    TARGET nve_canvas_gtk ALIAS nve::canvas_gtk TOOLKIT GTK
    SOURCES NveGtkCanvas.cpp LIBS nve::canvas_cxx
  )
endif()
