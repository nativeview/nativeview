cmake_minimum_required(VERSION 3.24)
project(nve_gtk_shell LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
if(APPLE)
  if(NOT DEFINED CMAKE_OBJC_COMPILER AND CMAKE_C_COMPILER)
    set(CMAKE_OBJC_COMPILER "${CMAKE_C_COMPILER}")
  endif()
  if(NOT DEFINED CMAKE_OBJCXX_COMPILER AND CMAKE_CXX_COMPILER)
    set(CMAKE_OBJCXX_COMPILER "${CMAKE_CXX_COMPILER}")
  endif()
  enable_language(OBJC)
  enable_language(OBJCXX)
  set(CMAKE_OBJC_STANDARD 11)
  set(CMAKE_OBJC_STANDARD_REQUIRED ON)
  set(CMAKE_OBJCXX_STANDARD 20)
  set(CMAKE_OBJCXX_STANDARD_REQUIRED ON)
endif()
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

find_package(PkgConfig REQUIRED)
pkg_check_modules(GTK4 REQUIRED IMPORTED_TARGET gtk4)

# `nve::host_cxx` + `nve::runtime` (libnve_runtime) + `nve::canvas_cxx` + app-module fixtures.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NveHostStack.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NveOsModules.cmake")

set(_nve_gtk_warnings -Wall -Wextra -Werror)

add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/backends/gtk"
  "${CMAKE_BINARY_DIR}/nve_backend_gtk"
)

add_executable(nve_gtk_shell main.cpp)
target_include_directories(nve_gtk_shell PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
target_compile_options(nve_gtk_shell PRIVATE ${_nve_gtk_warnings})
target_link_libraries(nve_gtk_shell PRIVATE nve::backend_gtk nve::canvas_cxx nve::svg_cxx)
nve_link_gtk_os_modules(nve_gtk_shell)
nve_link_app_scene_module(nve_gtk_shell gtk)

enable_testing()

nve_add_app_module_fixtures(nve_gtk_fixture)
add_executable(nve_gtk_shell_test
  tests/gtk_shell_test.cpp
  tests/gtk_shell_a11y_media_test.cpp
  tests/gtk_shell_canvas_pair_test.cpp
  tests/gtk_shadow_test.cpp
  tests/gtk_shell_svg_test.cpp
  tests/gtk_shell_input_parity_test.cpp
  tests/gtk_top_layer_test.cpp
  tests/gtk_shell_reconcile_test.cpp
  tests/gtk_window_manager_test.cpp
  tests/gtk_direct_modules_test.cpp
  tests/gtk_desktop_menu_test.cpp
)
target_include_directories(nve_gtk_shell_test PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
target_compile_options(nve_gtk_shell_test PRIVATE ${_nve_gtk_warnings})
nve_use_app_module_fixtures(nve_gtk_shell_test nve_gtk_fixture)
nve_use_direct_os_app_fixture(nve_gtk_shell_test nve_gtk_fixture)
target_link_libraries(nve_gtk_shell_test PRIVATE
  nve::backend_gtk
  nve::canvas_cxx
  nve::svg_cxx
  nve::host_test_support
  nve::svg_cxx_fixture
)
nve_link_gtk_os_modules(nve_gtk_shell_test)
nve_link_app_scene_module(nve_gtk_shell_test gtk)
add_test(NAME gtk_shell_test COMMAND nve_gtk_shell_test)
nve_host_sanitize(nve_backend_gtk nve_gtk_shell nve_gtk_shell_test)
