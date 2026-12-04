cmake_minimum_required(VERSION 3.24)
project(nve_toggle_gtk LANGUAGES C CXX)

if(NOT TARGET nve_toggle_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
  nve_find_gtk4()

  if(NOT TARGET nve::toggle_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nve_toggle_cxx")
  endif()

  nve_define_desktop_component_module(
    TARGET nve_toggle_gtk ALIAS nve::toggle_gtk TOOLKIT GTK
    SOURCES NveGtkToggle.cpp LIBS nve::toggle_cxx
  )
endif()
