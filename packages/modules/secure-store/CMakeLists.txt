cmake_minimum_required(VERSION 3.24)
project(nativeview_secure_store LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_os_module(
  NAME secure_store
  WIN_SOURCES            windows/core.c windows/NvSecureStoreWin.cpp
  WIN_LIBS               advapi32
  LINUX_SOURCES          linux/core.c linux/NvSecureStoreLinux.cpp
  LINUX_GIO_DEFINE       NV_SECURE_STORE_LINUX_HAS_GIO
  APPLE_SOURCES          apple/Sources/NativeViewSecureStoreAppleCore/core.m apple/NativeViewSecureStoreApple.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NativeViewSecureStoreAppleCore/include
  APPLE_FRAMEWORKS       CoreFoundation Security
)
