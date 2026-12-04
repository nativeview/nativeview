cmake_minimum_required(VERSION 3.24)
project(nve_canvas_qt LANGUAGES C CXX)

if(NOT TARGET nve_canvas_qt)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
  nve_find_qt6()
  nve_define_desktop_component_module(
    TARGET nve_canvas_qt ALIAS nve::canvas_qt TOOLKIT QT
    SOURCES NveQtCanvas.cpp LIBS nve::canvas_cxx
  )
endif()
