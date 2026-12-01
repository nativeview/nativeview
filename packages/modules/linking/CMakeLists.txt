cmake_minimum_required(VERSION 3.24)
project(nve_linking LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_os_module(
  NAME linking
  WIN_SOURCES         windows/NveLinkingWin.cpp
  WIN_LIBS            shell32 shlwapi ole32
  GTK_SOURCES         gtk/NveLinkingGtk.cpp
  QT_SOURCES          qt/NveLinkingQt.cpp
  QT_MAC_SOURCES      qt/NveLinkingQtMac.mm
  QT_WIN_LIBS         shlwapi
  QT_LINUX_GIO_DEFINE NVE_LINKING_QT_HAS_GIO
  APPLE_SOURCES       apple/NveLinkingApple.mm
  APPLE_FRAMEWORKS_IOS   UIKit
  APPLE_FRAMEWORKS_MACOS AppKit CoreServices
)
