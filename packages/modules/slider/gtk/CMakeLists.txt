cmake_minimum_required(VERSION 3.24)
project(nv_slider_gtk LANGUAGES C CXX)

if(NOT TARGET nv_slider_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_gtk4()

  if(NOT TARGET nv::slider_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_slider_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_slider_gtk ALIAS nv::slider_gtk TOOLKIT GTK
    SOURCES Core.cpp Fluid.cpp LIBS nv::slider_cxx
  )
endif()
