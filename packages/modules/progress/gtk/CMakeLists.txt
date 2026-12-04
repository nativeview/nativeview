cmake_minimum_required(VERSION 3.24)
project(nv_progress_gtk LANGUAGES C CXX)

if(NOT TARGET nv_progress_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_gtk4()

  if(NOT TARGET nv::progress_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_progress_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_progress_gtk ALIAS nv::progress_gtk TOOLKIT GTK
    SOURCES NvGtkProgress.cpp LIBS nv::progress_cxx
  )
endif()
