cmake_minimum_required(VERSION 3.24)
project(nve_gtk_shell LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

# Default desktop shell modules (override with -DNVE_MODULES="" for zero-plugin builds).
set(NVE_MODULES "image;text-input;svg;canvas;toggle;gauge;progress;date-text;charts" CACHE STRING "Semicolon-separated NVE modules linked into nve-gtk-shell")

include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NveDesktopToolkits.cmake")
nve_enable_apple_objc_if_needed()
nve_find_gtk4()

include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NveHostStack.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NveOsModules.cmake")

add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/backends/gtk"
  "${CMAKE_BINARY_DIR}/nve_backend_gtk"
)

add_executable(nve_gtk_shell main.cpp)
target_include_directories(nve_gtk_shell PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
nve_set_desktop_warnings(nve_gtk_shell)
target_link_libraries(nve_gtk_shell PRIVATE nve::backend_gtk)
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
  tests/gtk_shell_components_test.cpp
  tests/gtk_shell_input_parity_test.cpp
  tests/gtk_top_layer_test.cpp
  tests/gtk_shell_reconcile_test.cpp
  tests/gtk_window_manager_test.cpp
  tests/gtk_direct_modules_test.cpp
  tests/gtk_desktop_menu_test.cpp
)
target_include_directories(nve_gtk_shell_test PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
nve_set_desktop_warnings(nve_gtk_shell_test)
nve_use_app_module_fixtures(nve_gtk_shell_test nve_gtk_fixture)
nve_use_direct_os_app_fixture(nve_gtk_shell_test nve_gtk_fixture)
if(NOT TARGET nve::image_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/image/cxx" "${CMAKE_BINARY_DIR}/nve_image_cxx")
endif()
if(NOT TARGET nve::text_input_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/text-input/cxx" "${CMAKE_BINARY_DIR}/nve_text_input_cxx")
endif()
target_link_libraries(nve_gtk_shell_test PRIVATE
  nve::backend_gtk
  nve::image_cxx
  nve::text_input_cxx
  nve::canvas_cxx
  nve::svg_cxx
  nve::host_test_support
  nve::svg_cxx_fixture
)
nve_link_gtk_os_modules(nve_gtk_shell_test)
nve_link_app_scene_module(nve_gtk_shell_test gtk)
add_test(NAME gtk_shell_test COMMAND nve_gtk_shell_test)

# Minimal consumer compile-check: links ONLY `nve::backend_gtk` (zero `nve::{svg,canvas}_cxx`).
add_executable(nve_gtk_backend_consumer_check tests/gtk_backend_consumer_check.cpp)
nve_set_desktop_warnings(nve_gtk_backend_consumer_check)
target_link_libraries(nve_gtk_backend_consumer_check PRIVATE nve::backend_gtk)
add_test(NAME gtk_backend_consumer_check COMMAND nve_gtk_backend_consumer_check)

nve_host_sanitize(nve_backend_gtk nve_gtk_shell nve_gtk_shell_test nve_gtk_backend_consumer_check)
