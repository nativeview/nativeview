cmake_minimum_required(VERSION 3.24)
project(nv_charts_qt LANGUAGES C CXX)

if(NOT TARGET nv_charts_qt)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_qt6()

  if(NOT TARGET nv::charts_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_charts_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_charts_qt ALIAS nv::charts_qt TOOLKIT QT
    SOURCES NvQtCharts.cpp LIBS nv::charts_cxx
  )
endif()
