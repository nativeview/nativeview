cmake_minimum_required(VERSION 3.24)
project(nve_secure_store LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_os_module(
  NAME secure_store
  WIN_SOURCES          windows/NveSecureStoreWin.cpp
  WIN_LIBS             advapi32
  GTK_SOURCES          gtk/NveSecureStoreGtk.cpp
  QT_SOURCES           qt/NveSecureStoreQt.cpp
  QT_MAC_FRAMEWORKS    Security CoreFoundation
  QT_WIN_LIBS          nve::secure_store_win
  QT_LINUX_GIO_DEFINE  NVE_SECURE_STORE_QT_HAS_GIO
  QT_LINUX_GIO_SOURCES gtk/NveSecureStoreGtk.cpp
  APPLE_SOURCES        apple/NveSecureStoreApple.mm
  APPLE_FRAMEWORKS     CoreFoundation Security
)
