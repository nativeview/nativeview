cmake_minimum_required(VERSION 3.24)
project(nativeview_desktop_menu LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_os_module(
  NAME desktop_menu
  WIN_SOURCES            windows/nv_desktop_menu_win_core.c windows/NvDesktopMenuWin.cpp
  WIN_LIBS               user32 gdi32 shell32
  LINUX_SOURCES          linux/nv_desktop_menu_linux_sni_core.c
  LINUX_GIO_DEFINE       NV_DESKTOP_MENU_LINUX_HAS_GIO
  GTK_SOURCES            gtk/NvDesktopMenuGtk.cpp
  QT_SOURCES             qt/NvDesktopMenuQt.cpp
  APPLE_SOURCES          apple/Sources/NativeViewDesktopMenuAppleCore/nv_desktop_menu_apple_core.m apple/NativeViewDesktopMenuApple.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NativeViewDesktopMenuAppleCore/include
  APPLE_FRAMEWORKS_MACOS AppKit
)

if(TARGET nv_desktop_menu_gtk AND TARGET nv_desktop_menu_linux)
  target_link_libraries(nv_desktop_menu_gtk PRIVATE nv::desktop_menu_linux)
endif()

if(APPLE AND NOT IOS AND TARGET nv_desktop_menu_apple)
  target_sources(nv_desktop_menu_apple PRIVATE apple/NvQtAppleWindow.mm)
  set_source_files_properties(apple/NvQtAppleWindow.mm PROPERTIES COMPILE_FLAGS "-fobjc-arc")
endif()
