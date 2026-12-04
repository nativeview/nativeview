cmake_minimum_required(VERSION 3.24)
project(nativeview_secure_store LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_os_module(
  NAME secure_store
  WIN_SOURCES            windows/nv_secure_store_win_core.c windows/NvSecureStoreWin.cpp
  WIN_LIBS               advapi32
  LINUX_SOURCES          linux/nv_secure_store_linux_core.c linux/NvSecureStoreLinux.cpp
  LINUX_GIO_DEFINE       NV_SECURE_STORE_LINUX_HAS_GIO
  APPLE_SOURCES          apple/Sources/NativeViewSecureStoreAppleCore/nv_secure_store_apple_core.m apple/NativeViewSecureStoreApple.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NativeViewSecureStoreAppleCore/include
  APPLE_FRAMEWORKS       CoreFoundation Security
)
