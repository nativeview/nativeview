cmake_minimum_required(VERSION 3.24)
project(nv_charts_windows LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_ensure_abi_codegen()

if(NOT TARGET nv::charts_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_charts_cxx")
endif()

nv_define_desktop_component_module(
  TARGET nv_charts_windows ALIAS nv::charts_windows TOOLKIT WINDOWS
  SOURCES NvWinD2DCharts.cpp LIBS nv::charts_cxx WIN32_LIBS d2d1 dwrite
)
