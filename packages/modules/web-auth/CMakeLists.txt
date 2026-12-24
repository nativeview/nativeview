cmake_minimum_required(VERSION 3.24)
project(nativeview_web_auth LANGUAGES C CXX)
if(APPLE)
  enable_language(OBJC OBJCXX)
endif()

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_os_module(
  NAME web_auth
  AUTOREGISTER
  WIN_SOURCES   windows/core.c windows/Core.cpp
  WIN_LIBS      ws2_32 shell32 ole32 kernel32
  LINUX_SOURCES linux/core.c linux/Core.cpp
  LINUX_GIO_DEFINE NV_WEB_AUTH_LINUX_HAS_GIO
  APPLE_SOURCES apple/Sources/NativeViewWebAuthAppleCore/core.m apple/Core.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NativeViewWebAuthAppleCore/include
  APPLE_WEAK_FRAMEWORKS AuthenticationServices
  APPLE_FRAMEWORKS_MACOS AppKit
  APPLE_FRAMEWORKS_IOS UIKit
)

if(PROJECT_IS_TOP_LEVEL)
  enable_testing()
  nv_add_module_test(nv_web_auth_validation_test SOURCES cxx/tests/validation.cpp LIBS nv::web_auth_cxx)
  if(UNIX)
    find_package(Threads REQUIRED)
    nv_add_module_test(nv_web_auth_linux_loopback_test
      SOURCES cxx/tests/linux_loopback.c linux/core.c
      LIBS nv::web_auth_cxx Threads::Threads)
    target_include_directories(nv_web_auth_linux_loopback_test PRIVATE linux/include)
  endif()
endif()
