cmake_minimum_required(VERSION 3.24)
project(nve_system_env LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_os_module(
  NAME system_env
  WIN_SOURCES   windows/NveSystemEnvWin.cpp
  WIN_LIBS      advapi32 dwmapi user32
  GTK_SOURCES   gtk/NveSystemEnvGtk.cpp
  QT_SOURCES    qt/NveSystemEnvQt.cpp
  APPLE_SOURCES apple/NveSystemEnvApple.mm
  APPLE_FRAMEWORKS_IOS   UIKit
  APPLE_FRAMEWORKS_MACOS AppKit
)
