cmake_minimum_required(VERSION 3.24)
project(nv_native_component_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_apple_view_module(
  NAME native_component
  CAP_DIR native-component
  SOURCES NvAppleNativeComponent.mm
  FRAMEWORKS QuartzCore
)
