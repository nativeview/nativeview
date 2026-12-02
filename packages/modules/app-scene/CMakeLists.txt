cmake_minimum_required(VERSION 3.24)
project(nve_app_scene LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveModuleCxx.cmake")

if(IOS)
  set(_nve_app_scene_apple_sources
    apple/Sources/NveAppSceneUiKitCore/nve_app_scene_uikit_core.m
    apple/NveAppSceneUiKit.mm
  )
  set(_nve_app_scene_apple_inc apple/Sources/NveAppSceneUiKitCore/include)
else()
  set(_nve_app_scene_apple_sources
    apple/Sources/NveAppSceneAppleCore/nve_app_scene_apple_core.m
    apple/Sources/NveAppSceneAppleCore/nve_app_scene_apple_flyout.m
    apple/NveAppSceneApple.mm
    apple/NveAppSceneAppleOps.mm
  )
  set(_nve_app_scene_apple_inc
    apple/Sources/NveAppSceneAppleCore/include
    apple/Sources/NveAppSceneAppleCore
  )
endif()

nve_define_os_module(
  NAME app_scene
  APPLE_SOURCES          ${_nve_app_scene_apple_sources}
  APPLE_PRIVATE_INCLUDES ${_nve_app_scene_apple_inc}
  APPLE_FRAMEWORKS_MACOS AppKit QuartzCore
  APPLE_FRAMEWORKS_IOS   UIKit UserNotifications
  WIN_SOURCES            windows/nve_app_scene_win_core.c windows/NveAppSceneWin.cpp
  WIN_LIBS               user32 gdi32 ole32 uuid dwmapi
  LINUX_SOURCES          linux/nve_app_scene_linux_core.c
  LINUX_GIO_DEFINE       NVE_APP_SCENE_LINUX_HAS_GIO
  GTK_SOURCES            gtk/NveAppSceneGtk.cpp
  QT_SOURCES             qt/NveAppSceneQt.cpp
)

if(TARGET nve_app_scene_gtk AND TARGET nve_app_scene_linux)
  target_link_libraries(nve_app_scene_gtk PRIVATE nve::app_scene_linux)
endif()

if(TARGET nve_app_scene_qt AND TARGET nve_app_scene_linux)
  target_link_libraries(nve_app_scene_qt PRIVATE nve::app_scene_linux)
endif()
