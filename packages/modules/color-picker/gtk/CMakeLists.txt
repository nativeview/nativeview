cmake_minimum_required(VERSION 3.24)
project(nv_color_picker_gtk LANGUAGES C CXX)

if(NOT TARGET nv_color_picker_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_gtk4()

  if(NOT TARGET nv::color_picker_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_color_picker_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_color_picker_gtk ALIAS nv::color_picker_gtk TOOLKIT GTK
    SOURCES Core.cpp LIBS nv::color_picker_cxx
  )
endif()
