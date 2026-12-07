cmake_minimum_required(VERSION 3.20)
project(nv_slider_windows LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_ensure_abi_codegen()

if(NOT TARGET nv::slider_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_slider_cxx")
endif()

nv_define_desktop_component_module(
  TARGET nv_slider_windows ALIAS nv::slider_windows TOOLKIT WINDOWS
  SOURCES Component.cpp Control.cpp D2D.cpp LIBS nv::slider_cxx
  WIN32_LIBS comctl32 user32 gdi32 d2d1
)
