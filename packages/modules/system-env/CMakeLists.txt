cmake_minimum_required(VERSION 3.24)
project(nve_system_env LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_os_module(
  NAME system_env
  WIN_SOURCES            windows/nve_system_env_win_core.c windows/NveSystemEnvWin.cpp
  WIN_LIBS               advapi32 dwmapi user32
  LINUX_SOURCES          linux/nve_system_env_linux_core.c linux/NveSystemEnvLinux.cpp
  LINUX_GIO_DEFINE       NVE_SYSTEM_ENV_LINUX_HAS_GIO
  GTK_SOURCES            gtk/NveSystemEnvGtk.cpp
  QT_SOURCES             qt/NveSystemEnvQt.cpp
  APPLE_SOURCES          apple/Sources/NveSystemEnvAppleCore/nve_system_env_apple_core.m apple/NveSystemEnvApple.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NveSystemEnvAppleCore/include
  APPLE_FRAMEWORKS_IOS   UIKit
  APPLE_FRAMEWORKS_MACOS AppKit
)

if(TARGET nve_system_env_gtk AND TARGET nve_system_env_linux)
  target_link_libraries(nve_system_env_gtk PRIVATE nve::system_env_linux)
endif()
