cmake_minimum_required(VERSION 3.24)
project(nativeview_updater LANGUAGES C CXX)
if(APPLE)
  enable_language(OBJC OBJCXX)
endif()

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/cxx/NvUpdaterCAbi.cmake")

if(NOT TARGET nv::host_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../core/host-cxx" "${CMAKE_CURRENT_BINARY_DIR}/nv_host_cxx")
endif()

nv_define_os_module(
  NAME updater
  AUTOREGISTER
  WIN_SOURCES            windows/Host.cpp
  WIN_LIBS               wintrust crypt32 kernel32 user32 runtimeobject
  LINUX_SOURCES          linux/host.cpp
  APPLE_SOURCES          apple/Host.mm
  APPLE_FRAMEWORKS_IOS   UIKit StoreKit
  APPLE_FRAMEWORKS_MACOS AppKit
)

target_compile_definitions(nv_updater_cxx INTERFACE NV_HAS_UPDATER=1)
target_link_libraries(nv_updater_cxx INTERFACE nv::updater_cabi)
