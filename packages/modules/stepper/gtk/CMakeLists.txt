cmake_minimum_required(VERSION 3.24)
project(nv_stepper_gtk LANGUAGES C CXX)

if(NOT TARGET nv_stepper_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_gtk4()

  if(NOT TARGET nv::stepper_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_stepper_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_stepper_gtk ALIAS nv::stepper_gtk TOOLKIT GTK
    SOURCES Core.cpp LIBS nv::stepper_cxx
  )
endif()
