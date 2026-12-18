cmake_minimum_required(VERSION 3.24)
project(nativeview_clipboard LANGUAGES C CXX)
if(APPLE)
  enable_language(OBJC OBJCXX)
endif()

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_os_module(
  NAME clipboard
  AUTOREGISTER
  WIN_SOURCES   windows/core.c windows/codec.c windows/Core.cpp
  WIN_LIBS      user32
  GTK_SOURCES   gtk/Core.cpp
  QT_SOURCES    qt/Core.cpp
  APPLE_SOURCES apple/Sources/NativeViewClipboardAppleCore/core.m apple/Core.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NativeViewClipboardAppleCore/include
  APPLE_FRAMEWORKS_IOS   UIKit
  APPLE_FRAMEWORKS_MACOS AppKit
)
