cmake_minimum_required(VERSION 3.24)
project(nve_text_input_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")

set(_nve_text_input_apple_sources
  NveAppleTextInputHints.mm
  NveAppleTextInputProps.mm
  NveAppleTextInputState.mm
  NveAppleTextInputPlugin.mm
)
if(IOS)
  list(APPEND _nve_text_input_apple_sources NveIosInputField.mm)
else()
  list(APPEND _nve_text_input_apple_sources NveMacInputField.mm)
endif()

nve_define_apple_view_module(
  NAME text_input
  CAP_DIR text-input
  SOURCES ${_nve_text_input_apple_sources}
  FRAMEWORKS CoreGraphics QuartzCore
)
