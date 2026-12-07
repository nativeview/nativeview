cmake_minimum_required(VERSION 3.24)
project(nv_select_gtk LANGUAGES C CXX)

if(NOT TARGET nv_select_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_gtk4()

  if(NOT TARGET nv::select_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_select_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_select_gtk ALIAS nv::select_gtk TOOLKIT GTK
    SOURCES Core.cpp LIBS nv::select_cxx
  )
endif()
