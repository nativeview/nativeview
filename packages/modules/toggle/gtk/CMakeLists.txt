cmake_minimum_required(VERSION 3.24)
project(nv_toggle_gtk LANGUAGES C CXX)

if(NOT TARGET nv_toggle_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_gtk4()

  if(NOT TARGET nv::toggle_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_toggle_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_toggle_gtk ALIAS nv::toggle_gtk TOOLKIT GTK
    SOURCES NvGtkToggle.cpp LIBS nv::toggle_cxx
  )
endif()
