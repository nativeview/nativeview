cmake_minimum_required(VERSION 3.24)
project(nv_media_picker LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_os_module(
  NAME media_picker
  WIN_SOURCES            windows/core.c windows/Host.cpp
  LINUX_SOURCES          linux/core.c linux/Host.cpp
  APPLE_SOURCES          apple/Sources/NativeViewMediaPickerAppleCore/impl.m apple/Host.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NativeViewMediaPickerAppleCore/include
)
