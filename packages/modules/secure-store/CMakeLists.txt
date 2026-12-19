cmake_minimum_required(VERSION 3.24)
project(nativeview_secure_store LANGUAGES C CXX)
if(APPLE)
  enable_language(OBJC OBJCXX)
endif()

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_os_module(
  NAME secure_store
  AUTOREGISTER
  WIN_SOURCES            windows/core.c windows/Core.cpp
  WIN_LIBS               advapi32
  LINUX_SOURCES          linux/core.c linux/Core.cpp
  LINUX_GIO_DEFINE       NV_SECURE_STORE_LINUX_HAS_GIO
  APPLE_SOURCES          apple/Sources/NativeViewSecureStoreAppleCore/core.m apple/Core.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NativeViewSecureStoreAppleCore/include
  APPLE_FRAMEWORKS       CoreFoundation Security
)
