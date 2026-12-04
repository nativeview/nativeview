cmake_minimum_required(VERSION 3.24)
project(nve_svg_qt LANGUAGES C CXX)

if(NOT TARGET nve_svg_qt)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
  nve_find_qt6()

  add_library(nve_svg_qt STATIC NveQtSvg.cpp)
  add_library(nve::svg_qt ALIAS nve_svg_qt)
  set_target_properties(nve_svg_qt PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON)
  target_include_directories(nve_svg_qt PUBLIC
    "${CMAKE_CURRENT_SOURCE_DIR}/include"
    "${CMAKE_CURRENT_SOURCE_DIR}/../../../backends/qt"
  )
  nve_set_desktop_warnings(nve_svg_qt)
  target_link_libraries(nve_svg_qt PUBLIC nve::svg_cxx Qt6::Gui)
endif()
