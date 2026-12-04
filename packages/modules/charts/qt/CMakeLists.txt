cmake_minimum_required(VERSION 3.24)
project(nve_charts_qt LANGUAGES C CXX)

if(NOT TARGET nve_charts_qt)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
  nve_find_qt6()

  if(NOT TARGET nve::charts_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nve_charts_cxx")
  endif()

  nve_define_desktop_component_module(
    TARGET nve_charts_qt ALIAS nve::charts_qt TOOLKIT QT
    SOURCES NveQtCharts.cpp LIBS nve::charts_cxx
  )
endif()
