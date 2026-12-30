cmake_minimum_required(VERSION 3.24)
project(nv_text_input_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")

set(_nv_text_input_apple_sources
  CaretRect.mm
  ConversationContext.mm
  Delegate.mm
  Hints.mm
  Props.mm
  Spans.mm
  State.mm
  Plugin.mm
)
if(IOS OR TVOS OR VISIONOS)
  list(APPEND _nv_text_input_apple_sources IosInputField.mm)
else()
  list(APPEND _nv_text_input_apple_sources MacInputField.mm)
endif()

nv_define_apple_view_module(
  NAME text_input
  CAP_DIR text-input
  SOURCES ${_nv_text_input_apple_sources}
  FRAMEWORKS CoreGraphics QuartzCore
)
