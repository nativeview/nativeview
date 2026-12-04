cmake_minimum_required(VERSION 3.24)
project(nv_canvas_windows LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_ensure_abi_codegen()

if(NOT TARGET nv::canvas_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_CURRENT_BINARY_DIR}/nv_canvas_cxx")
endif()

nv_define_desktop_component_module(
  TARGET nv_canvas_windows ALIAS nv::canvas_windows TOOLKIT WINDOWS
  SOURCES NvWinD2DCanvas.cpp LIBS nv::canvas_cxx WIN32_LIBS d2d1
)
