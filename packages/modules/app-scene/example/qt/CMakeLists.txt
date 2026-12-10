cmake_minimum_required(VERSION 3.24)
project(nv_app_scene_qt_showcase LANGUAGES C CXX)

set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_C_EXTENSIONS OFF)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

if(APPLE)
  foreach(_nv_qt_hint IN ITEMS
      "/opt/homebrew/opt/qt" "/opt/homebrew/opt/qtbase"
      "/usr/local/opt/qt" "/usr/local/opt/qtbase")
    if(EXISTS "${_nv_qt_hint}/lib/cmake/Qt6")
      list(PREPEND CMAKE_PREFIX_PATH "${_nv_qt_hint}")
    endif()
  endforeach()
endif()

find_package(Qt6 REQUIRED COMPONENTS Widgets)

set(NV_HOST_CXX_BUILD_TESTS OFF CACHE BOOL "" FORCE)
add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../../../core/host-cxx"
  "${CMAKE_CURRENT_BINARY_DIR}/host-cxx"
)

set(NV_RUNTIME_NO_DEFAULT_FEATURES ON CACHE BOOL "" FORCE)
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../../cxx/cmake/NvRuntime.cmake")

set(NV_APP_SCENE_QT_HAS_GIO OFF)
if(CMAKE_SYSTEM_NAME STREQUAL "Linux")
  find_package(PkgConfig QUIET)
  if(PkgConfig_FOUND)
    pkg_check_modules(GIO QUIET IMPORTED_TARGET gio-2.0)
    if(GIO_FOUND)
      set(NV_APP_SCENE_QT_HAS_GIO ON)
    endif()
  endif()
endif()

add_executable(app_scene_qt_showcase
  main.cpp
  "${CMAKE_CURRENT_SOURCE_DIR}/../../qt/Core.cpp"
  "${CMAKE_CURRENT_SOURCE_DIR}/../../linux/shell_core.c"
)

target_compile_definitions(app_scene_qt_showcase PRIVATE QT_NO_KEYWORDS)
if(NV_APP_SCENE_QT_HAS_GIO)
  target_compile_definitions(app_scene_qt_showcase PRIVATE NV_APP_SCENE_LINUX_HAS_GIO=1)
endif()

target_include_directories(app_scene_qt_showcase PRIVATE
  "${CMAKE_CURRENT_SOURCE_DIR}/.."
  "${CMAKE_CURRENT_SOURCE_DIR}/../../qt/include"
  "${CMAKE_CURRENT_SOURCE_DIR}/../../linux/include"
  "${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/include"
  "${CMAKE_CURRENT_SOURCE_DIR}/../../../../../cxx/include"
)

target_link_libraries(app_scene_qt_showcase PRIVATE
  nv_host_cxx
  nv::host_test_support
  nv::runtime
  Qt6::Widgets
)
if(NV_APP_SCENE_QT_HAS_GIO)
  target_link_libraries(app_scene_qt_showcase PRIVATE PkgConfig::GIO)
endif()

if(MSVC)
  target_compile_definitions(app_scene_qt_showcase PRIVATE _CRT_SECURE_NO_WARNINGS)
  target_compile_options(app_scene_qt_showcase PRIVATE /W4 /WX)
else()
  target_compile_options(app_scene_qt_showcase PRIVATE -Wall -Wextra -Werror)
endif()

enable_testing()
add_test(
  NAME app_scene_qt_self_test
  COMMAND app_scene_qt_showcase --self-test
)
set_tests_properties(app_scene_qt_self_test PROPERTIES
  ENVIRONMENT "QT_QPA_PLATFORM=offscreen;DBUS_SESSION_BUS_ADDRESS=;XDG_RUNTIME_DIR=;DISPLAY="
)
