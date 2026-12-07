cmake_minimum_required(VERSION 3.24)
project(nv_shader_gtk LANGUAGES C CXX)

if(NOT TARGET nv_shader_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_gtk4()

  if(NOT TARGET nv::shader_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_shader_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_shader_gtk ALIAS nv::shader_gtk TOOLKIT GTK
    SOURCES PaintComponent.cpp LIBS nv::shader_cxx
  )
endif()
