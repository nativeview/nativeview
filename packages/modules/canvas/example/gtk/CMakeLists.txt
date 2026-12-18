cmake_minimum_required(VERSION 3.24)
project(nv_canvas_gtk_showcase LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

set(NV_HOST_CXX_BUILD_TESTS OFF CACHE BOOL "" FORCE)
set(NV_CANVAS_CXX_BUILD_TESTS OFF CACHE BOOL "" FORCE)
set(NV_RUNTIME_SKIP_CARGO ON CACHE BOOL "" FORCE)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_find_gtk4()

add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../gtk"
  "${CMAKE_CURRENT_BINARY_DIR}/canvas-gtk"
)

add_executable(canvas_gtk_showcase main.cpp)
target_link_libraries(canvas_gtk_showcase PRIVATE
  nv::canvas_gtk
  nv::host_test_support
  PkgConfig::GTK4
)
nv_set_desktop_warnings(canvas_gtk_showcase)

enable_testing()
add_test(
  NAME canvas_gtk_self_test
  COMMAND canvas_gtk_showcase --self-test
)
