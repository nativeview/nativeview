cmake_minimum_required(VERSION 3.24)
project(nve_gauge_qt LANGUAGES C CXX)

if(NOT TARGET nve_gauge_qt)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
  nve_find_qt6()

  if(NOT TARGET nve::gauge_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nve_gauge_cxx")
  endif()

  nve_define_desktop_component_module(
    TARGET nve_gauge_qt ALIAS nve::gauge_qt TOOLKIT QT
    SOURCES NveQtGauge.cpp LIBS nve::gauge_cxx
  )
endif()
