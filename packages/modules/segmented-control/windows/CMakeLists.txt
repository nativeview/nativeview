cmake_minimum_required(VERSION 3.20)
project(nv_segmented_control_windows LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_ensure_abi_codegen()

if(NOT TARGET nv::segmented_control_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_segmented_control_cxx")
endif()

nv_define_desktop_component_module(
  TARGET nv_segmented_control_windows ALIAS nv::segmented_control_windows TOOLKIT WINDOWS
  SOURCES Component.cpp Control.cpp D2D.cpp LIBS nv::segmented_control_cxx
  WIN32_LIBS comctl32 user32 gdi32 d2d1 dwrite
)
