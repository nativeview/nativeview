cmake_minimum_required(VERSION 3.24)
project(nve_canvas_gtk LANGUAGES C CXX)

if(NOT TARGET nve_canvas_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
  nve_find_gtk4()

  add_library(nve_canvas_gtk STATIC NveGtkCanvas.cpp)
  add_library(nve::canvas_gtk ALIAS nve_canvas_gtk)
  set_target_properties(nve_canvas_gtk PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON)
  target_include_directories(nve_canvas_gtk PUBLIC
    "${CMAKE_CURRENT_SOURCE_DIR}/include"
    "${CMAKE_CURRENT_SOURCE_DIR}/../../../backends/gtk"
  )
  nve_set_desktop_warnings(nve_canvas_gtk)
  target_link_libraries(nve_canvas_gtk PUBLIC nve::canvas_cxx PkgConfig::GTK4)
endif()
