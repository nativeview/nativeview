cmake_minimum_required(VERSION 3.24)
project(nv_gauge_qt LANGUAGES C CXX)

if(NOT TARGET nv_gauge_qt)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_qt6()

  if(NOT TARGET nv::gauge_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_gauge_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_gauge_qt ALIAS nv::gauge_qt TOOLKIT QT
    SOURCES Core.cpp Widget.cpp LIBS nv::gauge_cxx
  )
endif()
