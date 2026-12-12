cmake_minimum_required(VERSION 3.24)
project(nv_context_menu_gtk LANGUAGES C CXX)

if(NOT TARGET nv_context_menu_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_gtk4()

  if(NOT TARGET nv::context_menu_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_context_menu_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_context_menu_gtk ALIAS nv::context_menu_gtk TOOLKIT GTK
    SOURCES Core.cpp LIBS nv::context_menu_cxx
  )
endif()
