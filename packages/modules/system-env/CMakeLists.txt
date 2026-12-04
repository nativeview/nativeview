cmake_minimum_required(VERSION 3.24)
project(nativeview_system_env LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_os_module(
  NAME system_env
  WIN_SOURCES            windows/nv_system_env_win_core.c windows/NvSystemEnvWin.cpp
  WIN_LIBS               advapi32 dwmapi user32
  LINUX_SOURCES          linux/nv_system_env_linux_core.c linux/NvSystemEnvLinux.cpp
  LINUX_GIO_DEFINE       NV_SYSTEM_ENV_LINUX_HAS_GIO
  GTK_SOURCES            gtk/NvSystemEnvGtk.cpp
  QT_SOURCES             qt/NvSystemEnvQt.cpp
  APPLE_SOURCES          apple/Sources/NativeViewSystemEnvAppleCore/nv_system_env_apple_core.m apple/NativeViewSystemEnvApple.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NativeViewSystemEnvAppleCore/include
  APPLE_FRAMEWORKS_IOS   UIKit
  APPLE_FRAMEWORKS_MACOS AppKit
)

if(TARGET nv_system_env_gtk AND TARGET nv_system_env_linux)
  target_link_libraries(nv_system_env_gtk PRIVATE nv::system_env_linux)
endif()
