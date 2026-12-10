cmake_minimum_required(VERSION 3.24)
project(nv_app_scene_gtk_showcase LANGUAGES C CXX)

set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_C_EXTENSIONS OFF)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

find_package(PkgConfig REQUIRED)
pkg_check_modules(GTK4 REQUIRED IMPORTED_TARGET gtk4)
pkg_check_modules(GIO REQUIRED IMPORTED_TARGET gio-2.0)

set(NV_HOST_CXX_BUILD_TESTS OFF CACHE BOOL "" FORCE)
add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../../../core/host-cxx"
  "${CMAKE_CURRENT_BINARY_DIR}/host-cxx"
)

set(NV_RUNTIME_NO_DEFAULT_FEATURES ON CACHE BOOL "" FORCE)
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../../cxx/cmake/NvRuntime.cmake")

add_executable(app_scene_gtk_showcase
  main.cpp
  "${CMAKE_CURRENT_SOURCE_DIR}/../../gtk/Core.cpp"
  "${CMAKE_CURRENT_SOURCE_DIR}/../../linux/shell_core.c"
)

target_compile_definitions(app_scene_gtk_showcase PRIVATE
  NV_APP_SCENE_LINUX_HAS_GIO=1
)

target_include_directories(app_scene_gtk_showcase PRIVATE
  "${CMAKE_CURRENT_SOURCE_DIR}/.."
  "${CMAKE_CURRENT_SOURCE_DIR}/../../gtk/include"
  "${CMAKE_CURRENT_SOURCE_DIR}/../../linux/include"
  "${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/include"
  "${CMAKE_CURRENT_SOURCE_DIR}/../../../../../cxx/include"
)

target_link_libraries(app_scene_gtk_showcase PRIVATE
  nv_host_cxx
  nv::host_test_support
  nv::runtime
  PkgConfig::GTK4
  PkgConfig::GIO
)

if(NOT MSVC)
  target_compile_options(app_scene_gtk_showcase PRIVATE -Wall -Wextra -Werror)
endif()

enable_testing()
add_test(
  NAME app_scene_gtk_self_test
  COMMAND app_scene_gtk_showcase --self-test
)
set_tests_properties(app_scene_gtk_self_test PROPERTIES
  ENVIRONMENT "DBUS_SESSION_BUS_ADDRESS=;XDG_RUNTIME_DIR=;DISPLAY="
)
