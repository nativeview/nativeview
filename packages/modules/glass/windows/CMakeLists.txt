cmake_minimum_required(VERSION 3.24)
project(nv_glass_windows LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_ensure_abi_codegen()

if(NOT TARGET nv::glass_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_glass_cxx")
endif()

nv_define_desktop_component_module(
  TARGET nv_glass_windows ALIAS nv::glass_windows TOOLKIT WINDOWS
  SOURCES PaintComponent.cpp LIBS nv::glass_cxx WIN32_LIBS d2d1 dxguid
)
