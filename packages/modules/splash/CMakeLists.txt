cmake_minimum_required(VERSION 3.24)
project(nv_splash LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_os_module(
  NAME splash
  WIN_SOURCES            windows/core.c windows/Host.cpp
  LINUX_SOURCES          linux/core.c linux/Host.cpp
  APPLE_SOURCES          apple/Sources/NativeViewSplashAppleCore/impl.m apple/Host.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NativeViewSplashAppleCore/include
)
