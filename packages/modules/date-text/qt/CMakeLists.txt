cmake_minimum_required(VERSION 3.24)
project(nv_date_text_qt LANGUAGES C CXX)

if(NOT TARGET nv_date_text_qt)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_qt6()

  if(NOT TARGET nv::date_text_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_date_text_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_date_text_qt ALIAS nv::date_text_qt TOOLKIT QT
    SOURCES Core.cpp Widget.cpp LIBS nv::date_text_cxx
  )
endif()
