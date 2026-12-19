cmake_minimum_required(VERSION 3.24)
project(nv_media_picker LANGUAGES C CXX)
if(APPLE)
  enable_language(OBJC OBJCXX)
endif()

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_os_module(
  NAME media_picker
  AUTOREGISTER
  WIN_SOURCES            windows/core.c windows/Host.cpp
  LINUX_SOURCES          linux/core.c linux/Host.cpp
  APPLE_SOURCES          apple/Sources/NativeViewMediaPickerAppleCore/common.m
                         apple/Sources/NativeViewMediaPickerAppleCore/ios.m
                         apple/Sources/NativeViewMediaPickerAppleCore/macos.m
                         apple/Host.mm
                         apple/View.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NativeViewMediaPickerAppleCore/include
  APPLE_FRAMEWORKS       Foundation ImageIO UniformTypeIdentifiers
  APPLE_FRAMEWORKS_MACOS AppKit
  APPLE_FRAMEWORKS_IOS   UIKit
  APPLE_WEAK_FRAMEWORKS_IOS PhotosUI
)
