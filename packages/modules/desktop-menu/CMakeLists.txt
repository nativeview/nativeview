cmake_minimum_required(VERSION 3.24)
project(nativeview_desktop_menu LANGUAGES C CXX)
if(APPLE)
  enable_language(OBJC OBJCXX)
endif()

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_os_module(
  NAME desktop_menu
  AUTOREGISTER
  WIN_SOURCES            windows/core.c windows/state.c windows/ui.c
                         windows/window.c windows/menu.c windows/tray_anchor.c
                         windows/tray.c windows/Core.cpp
  WIN_LIBS               user32 gdi32 shell32
  LINUX_SOURCES          linux/sni_core.c linux/sni_dbusmenu.c linux/sni_tray.c
  LINUX_GIO_DEFINE       NV_DESKTOP_MENU_LINUX_HAS_GIO
  GTK_SOURCES            gtk/Core.cpp gtk/AutoRegister.cpp
  QT_SOURCES             qt/Core.cpp
  APPLE_SOURCES          apple/Sources/NativeViewDesktopMenuAppleCore/core.m
                         apple/Sources/NativeViewDesktopMenuAppleCore/target.m
                         apple/Sources/NativeViewDesktopMenuAppleCore/menu.m
                         apple/Sources/NativeViewDesktopMenuAppleCore/tray.m
                         apple/Sources/NativeViewDesktopMenuAppleCore/inspect.m
                         apple/Core.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NativeViewDesktopMenuAppleCore/include
  APPLE_FRAMEWORKS_MACOS AppKit
)

if(TARGET nv_desktop_menu_gtk AND TARGET nv_desktop_menu_linux)
  target_link_libraries(nv_desktop_menu_gtk PRIVATE nv::desktop_menu_linux)
endif()

if(APPLE AND NOT (IOS OR TVOS OR VISIONOS OR WATCHOS) AND TARGET nv_desktop_menu_apple)
  target_sources(nv_desktop_menu_apple PRIVATE apple/QtAppleWindow.mm)
  set_source_files_properties(apple/QtAppleWindow.mm PROPERTIES COMPILE_FLAGS "-fobjc-arc")
endif()
