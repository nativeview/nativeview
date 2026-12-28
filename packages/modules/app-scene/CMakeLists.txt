cmake_minimum_required(VERSION 3.24)
project(nativeview_app_scene LANGUAGES C CXX)
if(APPLE)
  enable_language(OBJC OBJCXX)
endif()

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

if(IOS OR TVOS OR VISIONOS)
  set(_nv_app_scene_apple_sources
    apple/Sources/NativeViewAppSceneUiKitCore/core.m
    apple/Sources/NativeViewAppSceneUiKitCore/present.m
    apple/UiKit.mm
    apple/UiKitAutoRegister.mm
  )
  set(_nv_app_scene_apple_inc apple/Sources/NativeViewAppSceneUiKitCore/include)
else()
  set(_nv_app_scene_apple_sources
    apple/Sources/NativeViewAppSceneAppleCore/core.m
    apple/Sources/NativeViewAppSceneAppleCore/flyout.m
    apple/Sources/NativeViewAppSceneAppleCore/progress.m
    apple/Core.mm
    apple/Ops.mm
    apple/AutoRegister.mm
  )
  set(_nv_app_scene_apple_inc apple/Sources/NativeViewAppSceneAppleCore/include)
endif()

nv_define_os_module(
  NAME app_scene
  AUTOREGISTER
  APPLE_SOURCES          ${_nv_app_scene_apple_sources}
  APPLE_PRIVATE_INCLUDES ${_nv_app_scene_apple_inc}
  APPLE_FRAMEWORKS_MACOS AppKit QuartzCore
  APPLE_FRAMEWORKS_IOS      UIKit
  APPLE_WEAK_FRAMEWORKS_IOS UserNotifications
  WIN_SOURCES            windows/shell_core.c windows/badge.c windows/Core.cpp windows/input_pane.c
  WIN_LIBS               user32 gdi32 ole32 uuid dwmapi
  LINUX_SOURCES          linux/shell_core.c
  LINUX_GIO_DEFINE       NV_APP_SCENE_LINUX_HAS_GIO
  GTK_SOURCES            gtk/Core.cpp
  QT_SOURCES             qt/Core.cpp
)

if(TARGET nv_app_scene_gtk AND TARGET nv_app_scene_linux)
  target_link_libraries(nv_app_scene_gtk PRIVATE nv::app_scene_linux)
endif()

if(TARGET nv_app_scene_qt AND TARGET nv_app_scene_linux)
  target_link_libraries(nv_app_scene_qt PRIVATE nv::app_scene_linux)
endif()

if(BUILD_TESTING AND TARGET nv_app_scene_linux AND TARGET PkgConfig::_NV_LINUX_app_scene_GIO)
  find_program(NV_DBUS_RUN_SESSION dbus-run-session)
  if(NV_DBUS_RUN_SESSION)
    add_executable(nv_app_scene_launcher_test linux/tests/launcher.c)
    target_link_libraries(nv_app_scene_launcher_test PRIVATE nv_app_scene_linux PkgConfig::_NV_LINUX_app_scene_GIO)
    add_test(NAME app_scene_launcher COMMAND "${NV_DBUS_RUN_SESSION}" -- $<TARGET_FILE:nv_app_scene_launcher_test>)
  endif()
endif()

if(BUILD_TESTING AND WIN32)
  add_executable(nv_app_scene_taskbar_test windows/tests/taskbar.c)
  target_link_libraries(nv_app_scene_taskbar_test PRIVATE nv_app_scene_win)
  add_test(NAME app_scene_taskbar_reentrant_destroy COMMAND nv_app_scene_taskbar_test)
endif()
