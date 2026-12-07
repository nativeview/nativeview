cmake_minimum_required(VERSION 3.24)
project(nv_text_input_gtk LANGUAGES C CXX)

if(NOT TARGET nv_text_input_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_gtk4()

  if(NOT TARGET nv::text_input_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_text_input_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_text_input_gtk ALIAS nv::text_input_gtk TOOLKIT GTK
    SOURCES Core.cpp Spans.cpp LIBS nv::text_input_cxx
  )
endif()
