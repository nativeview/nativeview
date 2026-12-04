cmake_minimum_required(VERSION 3.24)
project(nve_progress_gtk LANGUAGES C CXX)

if(NOT TARGET nve_progress_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
  nve_find_gtk4()

  if(NOT TARGET nve::progress_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nve_progress_cxx")
  endif()

  nve_define_desktop_component_module(
    TARGET nve_progress_gtk ALIAS nve::progress_gtk TOOLKIT GTK
    SOURCES NveGtkProgress.cpp LIBS nve::progress_cxx
  )
endif()
