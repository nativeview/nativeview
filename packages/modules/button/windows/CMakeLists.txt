cmake_minimum_required(VERSION 3.20)
project(nv_button_windows LANGUAGES C CXX)

# C++20 `nv.button` Windows leaf: portable `ButtonResolvedState` + Direct2D fallback
# `WinPaintComponent` and Win32 `BUTTON` child-HWND `WinNativeViewComponent` plugin.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_ensure_abi_codegen()

if(NOT TARGET nv::button_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_button_cxx")
endif()

nv_define_desktop_component_module(
  TARGET nv_button_windows ALIAS nv::button_windows TOOLKIT WINDOWS
  SOURCES Component.cpp Control.cpp LIBS nv::button_cxx
  WIN32_LIBS comctl32 user32 gdi32 d2d1 dwrite
)
