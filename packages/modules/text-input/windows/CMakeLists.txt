cmake_minimum_required(VERSION 3.20)
project(nve_text_input_windows LANGUAGES C CXX)

# C++20 `nve.text_input` Windows leaf: portable `TextInputSnapshot` + `ControlledText` state
# and Win32 `EDIT` child-HWND + IME + UIA `WinNativeViewComponent` plugin.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
nve_ensure_abi_codegen()

if(NOT TARGET nve::text_input_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nve_text_input_cxx")
endif()

nve_define_desktop_component_module(
  TARGET nve_text_input_windows ALIAS nve::text_input_windows TOOLKIT WINDOWS
  SOURCES NveWinTextInputComponent.cpp NveWinEditControl.cpp LIBS nve::text_input_cxx
  WIN32_LIBS comctl32 imm32 user32 gdi32 d2d1 dwrite
)
