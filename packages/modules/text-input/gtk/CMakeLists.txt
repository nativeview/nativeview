cmake_minimum_required(VERSION 3.24)
project(nve_text_input_gtk LANGUAGES C CXX)

if(NOT TARGET nve_text_input_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
  nve_find_gtk4()

  if(NOT TARGET nve::text_input_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nve_text_input_cxx")
  endif()

  nve_define_desktop_component_module(
    TARGET nve_text_input_gtk ALIAS nve::text_input_gtk TOOLKIT GTK
    SOURCES NveGtkTextInput.cpp LIBS nve::text_input_cxx
  )
endif()
