cmake_minimum_required(VERSION 3.24)
project(nve_clipboard LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_os_module(
  NAME clipboard
  WIN_SOURCES   windows/nve_clipboard_win_core.c windows/NveClipboardWin.cpp
  WIN_LIBS      user32
  GTK_SOURCES   gtk/NveClipboardGtk.cpp
  QT_SOURCES    qt/NveClipboardQt.cpp
  APPLE_SOURCES apple/Sources/NveClipboardAppleCore/nve_clipboard_apple_core.m apple/NveClipboardApple.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NveClipboardAppleCore/include
  APPLE_FRAMEWORKS_IOS   UIKit
  APPLE_FRAMEWORKS_MACOS AppKit
)
