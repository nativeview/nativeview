cmake_minimum_required(VERSION 3.24)
project(nve_svg_qt LANGUAGES C CXX)

if(NOT TARGET nve_svg_qt)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
  nve_find_qt6()
  nve_define_desktop_component_module(
    TARGET nve_svg_qt ALIAS nve::svg_qt TOOLKIT QT
    SOURCES NveQtSvg.cpp LIBS nve::svg_cxx
  )
endif()
