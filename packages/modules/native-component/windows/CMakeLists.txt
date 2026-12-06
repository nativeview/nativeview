cmake_minimum_required(VERSION 3.20)
project(nv_native_component_windows LANGUAGES C CXX)

# Windows `nv.native_component` leaf: app-registered child-`HWND` factories, placed by the
# `WinNativeChildHook`, with a `STATIC` placeholder for unregistered names.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_ensure_abi_codegen()

if(NOT TARGET nv::native_component_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_native_component_cxx")
endif()

nv_define_desktop_component_module(
  TARGET nv_native_component_windows ALIAS nv::native_component_windows TOOLKIT WINDOWS
  SOURCES NvWinNativeComponent.cpp LIBS nv::native_component_cxx WIN32_LIBS user32 gdi32
)
