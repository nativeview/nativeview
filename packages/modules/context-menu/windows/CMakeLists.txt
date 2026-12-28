cmake_minimum_required(VERSION 3.20)
project(nv_context_menu_windows LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_ensure_abi_codegen()

if(NOT TARGET nv::context_menu_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_context_menu_cxx")
endif()

nv_define_desktop_component_module(
  TARGET nv_context_menu_windows ALIAS nv::context_menu_windows TOOLKIT WINDOWS
  SOURCES Component.cpp Control.cpp LIBS nv::context_menu_cxx
  WIN32_LIBS user32 comctl32
)
