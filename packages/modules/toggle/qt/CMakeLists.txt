cmake_minimum_required(VERSION 3.24)
project(nve_toggle_qt LANGUAGES C CXX)

if(NOT TARGET nve_toggle_qt)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
  nve_find_qt6()

  if(NOT TARGET nve::toggle_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nve_toggle_cxx")
  endif()

  nve_define_desktop_component_module(
    TARGET nve_toggle_qt ALIAS nve::toggle_qt TOOLKIT QT
    SOURCES NveQtToggle.cpp LIBS nve::toggle_cxx
  )
endif()
