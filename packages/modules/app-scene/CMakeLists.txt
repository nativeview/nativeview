cmake_minimum_required(VERSION 3.24)
project(nativeview_app_scene LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

if(IOS)
  set(_nv_app_scene_apple_sources
    apple/Sources/NativeViewAppSceneUiKitCore/nv_app_scene_uikit_core.m
    apple/NvAppSceneUiKit.mm
  )
  set(_nv_app_scene_apple_inc apple/Sources/NativeViewAppSceneUiKitCore/include)
else()
  set(_nv_app_scene_apple_sources
    apple/Sources/NativeViewAppSceneAppleCore/nv_app_scene_apple_core.m
    apple/Sources/NativeViewAppSceneAppleCore/nv_app_scene_apple_flyout.m
    apple/NativeViewAppSceneApple.mm
    apple/NvAppSceneAppleOps.mm
  )
  set(_nv_app_scene_apple_inc
    apple/Sources/NativeViewAppSceneAppleCore/include
    apple/Sources/NativeViewAppSceneAppleCore
  )
endif()

nv_define_os_module(
  NAME app_scene
  APPLE_SOURCES          ${_nv_app_scene_apple_sources}
  APPLE_PRIVATE_INCLUDES ${_nv_app_scene_apple_inc}
  APPLE_FRAMEWORKS_MACOS AppKit QuartzCore
  APPLE_FRAMEWORKS_IOS   UIKit UserNotifications
  WIN_SOURCES            windows/nv_app_scene_win_core.c windows/NvAppSceneWin.cpp
  WIN_LIBS               user32 gdi32 ole32 uuid dwmapi
  LINUX_SOURCES          linux/nv_app_scene_linux_core.c
  LINUX_GIO_DEFINE       NV_APP_SCENE_LINUX_HAS_GIO
  GTK_SOURCES            gtk/NvAppSceneGtk.cpp
  QT_SOURCES             qt/NvAppSceneQt.cpp
)

if(TARGET nv_app_scene_gtk AND TARGET nv_app_scene_linux)
  target_link_libraries(nv_app_scene_gtk PRIVATE nv::app_scene_linux)
endif()

if(TARGET nv_app_scene_qt AND TARGET nv_app_scene_linux)
  target_link_libraries(nv_app_scene_qt PRIVATE nv::app_scene_linux)
endif()
