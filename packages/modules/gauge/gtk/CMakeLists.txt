cmake_minimum_required(VERSION 3.24)
project(nv_gauge_gtk LANGUAGES C CXX)

if(NOT TARGET nv_gauge_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_gtk4()

  if(NOT TARGET nv::gauge_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_gauge_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_gauge_gtk ALIAS nv::gauge_gtk TOOLKIT GTK
    SOURCES Core.cpp Widget.cpp LIBS nv::gauge_cxx
  )
endif()
