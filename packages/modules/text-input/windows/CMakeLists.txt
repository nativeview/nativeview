cmake_minimum_required(VERSION 3.20)
project(nv_text_input_windows LANGUAGES C CXX)

# C++20 `nv.text_input` Windows leaf: portable `TextInputSnapshot` + `ControlledText` state
# and Win32 `EDIT` child-HWND + IME + UIA `WinNativeViewComponent` plugin.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_ensure_abi_codegen()

if(NOT TARGET nv::text_input_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_text_input_cxx")
endif()

nv_define_desktop_component_module(
  TARGET nv_text_input_windows ALIAS nv::text_input_windows TOOLKIT WINDOWS
  SOURCES Component.cpp EditControl.cpp Selection.cpp Spans.cpp LIBS nv::text_input_cxx
  WIN32_LIBS comctl32 imm32 user32 gdi32 d2d1 dwrite usp10
)
