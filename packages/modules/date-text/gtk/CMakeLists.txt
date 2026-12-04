cmake_minimum_required(VERSION 3.24)
project(nve_date_text_gtk LANGUAGES C CXX)

if(NOT TARGET nve_date_text_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
  nve_find_gtk4()

  if(NOT TARGET nve::date_text_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nve_date_text_cxx")
  endif()

  nve_define_desktop_component_module(
    TARGET nve_date_text_gtk ALIAS nve::date_text_gtk TOOLKIT GTK
    SOURCES NveGtkDateText.cpp LIBS nve::date_text_cxx
  )
endif()
