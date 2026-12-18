cmake_minimum_required(VERSION 3.24)
project(nv_svg_gtk_showcase LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

set(NV_HOST_CXX_BUILD_TESTS OFF CACHE BOOL "" FORCE)
set(NV_SVG_CXX_BUILD_TESTS OFF CACHE BOOL "" FORCE)
set(NV_RUNTIME_SKIP_CARGO ON CACHE BOOL "" FORCE)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_find_gtk4()

add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../gtk"
  "${CMAKE_CURRENT_BINARY_DIR}/svg-gtk"
)

add_executable(svg_gtk_showcase main.cpp)
target_link_libraries(svg_gtk_showcase PRIVATE
  nv::svg_gtk
  nv::host_test_support
  PkgConfig::GTK4
)
nv_set_desktop_warnings(svg_gtk_showcase)

enable_testing()
add_test(
  NAME svg_gtk_self_test
  COMMAND svg_gtk_showcase --self-test
)
