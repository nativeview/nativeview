cmake_minimum_required(VERSION 3.24)
project(nv_segmented_control_gtk LANGUAGES C CXX)

if(NOT TARGET nv_segmented_control_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_gtk4()

  if(NOT TARGET nv::segmented_control_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_segmented_control_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_segmented_control_gtk ALIAS nv::segmented_control_gtk TOOLKIT GTK
    SOURCES Core.cpp LIBS nv::segmented_control_cxx
  )
endif()
