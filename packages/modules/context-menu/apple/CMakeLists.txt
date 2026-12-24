cmake_minimum_required(VERSION 3.24)
project(nv_context_menu_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_apple_view_module(
  NAME context_menu
  CAP_DIR context-menu
  SOURCES
    Plugin.mm
    Mac.mm
    MacTracking.mm
    Ios.mm
    IosOverlay.mm
    Tv.mm
  FRAMEWORKS CoreGraphics QuartzCore
)
