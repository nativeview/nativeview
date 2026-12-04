cmake_minimum_required(VERSION 3.24)
project(nv_progress_qt LANGUAGES C CXX)

if(NOT TARGET nv_progress_qt)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_qt6()

  if(NOT TARGET nv::progress_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_progress_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_progress_qt ALIAS nv::progress_qt TOOLKIT QT
    SOURCES NvQtProgress.cpp LIBS nv::progress_cxx
  )
endif()
