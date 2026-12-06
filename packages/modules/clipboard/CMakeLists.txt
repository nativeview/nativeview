cmake_minimum_required(VERSION 3.24)
project(nativeview_clipboard LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_os_module(
  NAME clipboard
  WIN_SOURCES   windows/core.c windows/NvClipboardWin.cpp
  WIN_LIBS      user32
  GTK_SOURCES   gtk/NvClipboardGtk.cpp
  QT_SOURCES    qt/NvClipboardQt.cpp
  APPLE_SOURCES apple/Sources/NativeViewClipboardAppleCore/core.m apple/NativeViewClipboardApple.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NativeViewClipboardAppleCore/include
  APPLE_FRAMEWORKS_IOS   UIKit
  APPLE_FRAMEWORKS_MACOS AppKit
)
