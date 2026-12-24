cmake_minimum_required(VERSION 3.24)
project(nv_splash LANGUAGES C CXX)
if(APPLE)
  enable_language(OBJC OBJCXX)
endif()

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_os_module(
  NAME splash
  AUTOREGISTER
  WIN_SOURCES            windows/core.c windows/overlay.cpp windows/Host.cpp
  WIN_LIBS               user32 gdi32 msimg32
  LINUX_SOURCES          linux/core.c linux/Host.cpp
  GTK_SOURCES            gtk/overlay.cpp
  QT_SOURCES             qt/overlay.cpp
  APPLE_SOURCES          apple/Sources/NativeViewSplashAppleCore/impl.m apple/Host.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NativeViewSplashAppleCore/include
  APPLE_FRAMEWORKS       Foundation QuartzCore
  APPLE_FRAMEWORKS_MACOS AppKit
  APPLE_FRAMEWORKS_IOS   UIKit
)

if(TARGET nv_splash_gtk AND TARGET nv_splash_linux)
  target_compile_definitions(nv_splash_gtk PRIVATE NV_HAVE_GTK4=1)
  target_link_libraries(nv_splash_gtk PRIVATE nv::splash_linux)
endif()

if(TARGET nv_splash_qt AND TARGET nv_splash_linux)
  target_compile_definitions(nv_splash_qt PRIVATE NV_HAVE_QT6=1)
  target_link_libraries(nv_splash_qt PRIVATE nv::splash_linux)
endif()

if(PROJECT_IS_TOP_LEVEL)
  enable_testing()
  nv_add_module_test(nv_splash_state_machine_test SOURCES cxx/tests/state_machine.cpp LIBS nv::splash_cxx)
  # Both desktop providers keep their state in portable code, so one test drives them wherever
  # there are POSIX threads, which the Linux provider locks with.
  if(NOT MSVC)
    nv_add_module_test(nv_splash_hosts_test
      SOURCES cxx/tests/hosts.cpp linux/core.c linux/Host.cpp windows/core.c windows/Host.cpp
      LIBS nv::splash_cxx)
    target_include_directories(nv_splash_hosts_test PRIVATE linux/include windows/include)
  endif()
endif()
