cmake_minimum_required(VERSION 3.24)
project(nve_svg_gtk LANGUAGES C CXX)

if(NOT TARGET nve_svg_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
  nve_find_gtk4()
  nve_define_desktop_component_module(
    TARGET nve_svg_gtk ALIAS nve::svg_gtk TOOLKIT GTK
    SOURCES NveGtkSvg.cpp LIBS nve::svg_cxx
  )
endif()
