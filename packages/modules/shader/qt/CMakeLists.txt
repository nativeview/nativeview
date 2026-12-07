cmake_minimum_required(VERSION 3.24)
project(nv_shader_qt LANGUAGES C CXX)

if(NOT TARGET nv_shader_qt)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_qt6()

  if(NOT TARGET nv::shader_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_shader_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_shader_qt ALIAS nv::shader_qt TOOLKIT QT
    SOURCES PaintComponent.cpp LIBS nv::shader_cxx
  )
endif()
