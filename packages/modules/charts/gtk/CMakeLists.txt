cmake_minimum_required(VERSION 3.24)
project(nve_charts_gtk LANGUAGES C CXX)

if(NOT TARGET nve_charts_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
  nve_find_gtk4()

  if(NOT TARGET nve::charts_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nve_charts_cxx")
  endif()

  nve_define_desktop_component_module(
    TARGET nve_charts_gtk ALIAS nve::charts_gtk TOOLKIT GTK
    SOURCES NveGtkCharts.cpp LIBS nve::charts_cxx
  )
endif()
