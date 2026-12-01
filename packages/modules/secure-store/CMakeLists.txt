cmake_minimum_required(VERSION 3.24)
project(nve_secure_store LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_os_module(
  NAME secure_store
  WIN_SOURCES            windows/nve_secure_store_win_core.c windows/NveSecureStoreWin.cpp
  WIN_LIBS               advapi32
  LINUX_SOURCES          linux/nve_secure_store_linux_core.c linux/NveSecureStoreLinux.cpp
  LINUX_GIO_DEFINE       NVE_SECURE_STORE_LINUX_HAS_GIO
  APPLE_SOURCES          apple/Sources/NveSecureStoreAppleCore/nve_secure_store_apple_core.m apple/NveSecureStoreApple.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NveSecureStoreAppleCore/include
  APPLE_FRAMEWORKS       CoreFoundation Security
)
