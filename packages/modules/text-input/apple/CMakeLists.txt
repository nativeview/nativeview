cmake_minimum_required(VERSION 3.24)
project(nv_text_input_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")

set(_nv_text_input_apple_sources
  NvAppleTextInputHints.mm
  NvAppleTextInputProps.mm
  NvAppleTextInputState.mm
  NvAppleTextInputPlugin.mm
)
if(IOS)
  list(APPEND _nv_text_input_apple_sources NvIosInputField.mm)
else()
  list(APPEND _nv_text_input_apple_sources NvMacInputField.mm)
endif()

nv_define_apple_view_module(
  NAME text_input
  CAP_DIR text-input
  SOURCES ${_nv_text_input_apple_sources}
  FRAMEWORKS CoreGraphics QuartzCore
)
