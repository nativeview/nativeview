cmake_minimum_required(VERSION 3.24)
project(nv_glass_gtk LANGUAGES C CXX)

if(NOT TARGET nv_glass_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_gtk4()

  if(NOT TARGET nv::glass_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_glass_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_glass_gtk ALIAS nv::glass_gtk TOOLKIT GTK
    SOURCES Component.cpp LIBS nv::glass_cxx PkgConfig::GTK4
  )
endif()
