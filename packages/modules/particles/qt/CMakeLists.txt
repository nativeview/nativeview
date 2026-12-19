cmake_minimum_required(VERSION 3.24)
project(nv_particles_qt LANGUAGES C CXX)

if(NOT TARGET nv_particles_qt)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_qt6()

  if(NOT TARGET nv::particles_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_particles_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_particles_qt ALIAS nv::particles_qt TOOLKIT QT
    SOURCES PaintComponent.cpp LIBS nv::particles_cxx
  )
endif()
