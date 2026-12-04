cmake_minimum_required(VERSION 3.24)
project(nve_image_gtk LANGUAGES C CXX)

if(NOT TARGET nve_image_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
  nve_find_gtk4()

  if(NOT TARGET nve::image_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nve_image_cxx")
  endif()

  nve_define_desktop_component_module(
    TARGET nve_image_gtk ALIAS nve::image_gtk TOOLKIT GTK
    SOURCES NveGtkImage.cpp LIBS nve::image_cxx
  )
endif()
