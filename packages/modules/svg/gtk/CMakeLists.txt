cmake_minimum_required(VERSION 3.24)
project(nv_svg_gtk LANGUAGES C CXX)

if(NOT TARGET nv_svg_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_gtk4()
  nv_define_desktop_component_module(
    TARGET nv_svg_gtk ALIAS nv::svg_gtk TOOLKIT GTK
    SOURCES Core.cpp SvgWidget.cpp LIBS nv::svg_cxx
  )
endif()
