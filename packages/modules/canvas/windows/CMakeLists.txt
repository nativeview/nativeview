cmake_minimum_required(VERSION 3.24)
project(nve_canvas_windows LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
nve_ensure_abi_codegen()

if(NOT TARGET nve::canvas_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_CURRENT_BINARY_DIR}/nve_canvas_cxx")
endif()

nve_define_desktop_component_module(
  TARGET nve_canvas_windows ALIAS nve::canvas_windows TOOLKIT WINDOWS
  SOURCES NveWinD2DCanvas.cpp LIBS nve::canvas_cxx WIN32_LIBS d2d1
)
