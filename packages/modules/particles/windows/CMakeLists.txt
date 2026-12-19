cmake_minimum_required(VERSION 3.24)
project(nv_particles_windows LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_ensure_abi_codegen()

if(NOT TARGET nv::particles_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_particles_cxx")
endif()

nv_define_desktop_component_module(
  TARGET nv_particles_windows ALIAS nv::particles_windows TOOLKIT WINDOWS
  SOURCES PaintComponent.cpp LIBS nv::particles_cxx WIN32_LIBS d2d1
)
