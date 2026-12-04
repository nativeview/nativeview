cmake_minimum_required(VERSION 3.24)
project(nve_charts_windows LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
nve_ensure_abi_codegen()

if(NOT TARGET nve::charts_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nve_charts_cxx")
endif()

nve_define_desktop_component_module(
  TARGET nve_charts_windows ALIAS nve::charts_windows TOOLKIT WINDOWS
  SOURCES NveWinD2DCharts.cpp LIBS nve::charts_cxx WIN32_LIBS d2d1 dwrite
)
