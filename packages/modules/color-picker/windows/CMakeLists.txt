cmake_minimum_required(VERSION 3.20)
project(nv_color_picker_windows LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_ensure_abi_codegen()

if(NOT TARGET nv::color_picker_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_color_picker_cxx")
endif()

nv_define_desktop_component_module(
  TARGET nv_color_picker_windows ALIAS nv::color_picker_windows TOOLKIT WINDOWS
  SOURCES Component.cpp Control.cpp D2D.cpp LIBS nv::color_picker_cxx
  WIN32_LIBS comctl32 comdlg32 user32 gdi32 d2d1 dwrite
)
