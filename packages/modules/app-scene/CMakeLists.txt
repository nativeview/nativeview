cmake_minimum_required(VERSION 3.24)
project(nve_app_scene LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_os_module(
  NAME app_scene
  WIN_SOURCES       windows/nve_app_scene_win_core.c windows/NveAppSceneWin.cpp
  WIN_LIBS          user32 gdi32 ole32 uuid dwmapi
  LINUX_SOURCES     linux/nve_app_scene_linux_core.c
  LINUX_GIO_DEFINE  NVE_APP_SCENE_LINUX_HAS_GIO
  GTK_SOURCES       gtk/NveAppSceneGtk.cpp
  QT_SOURCES        qt/NveAppSceneQt.cpp
)

if(TARGET nve_app_scene_gtk AND TARGET nve_app_scene_linux)
  target_link_libraries(nve_app_scene_gtk PRIVATE nve::app_scene_linux)
endif()

if(TARGET nve_app_scene_qt AND TARGET nve_app_scene_linux)
  target_link_libraries(nve_app_scene_qt PRIVATE nve::app_scene_linux)
endif()
