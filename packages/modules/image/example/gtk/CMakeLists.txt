cmake_minimum_required(VERSION 3.24)
project(nv_image_gtk_showcase LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

set(NV_HOST_CXX_BUILD_TESTS OFF CACHE BOOL "" FORCE)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_find_gtk4()

add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../../../backends/gtk"
  "${CMAKE_CURRENT_BINARY_DIR}/backend-gtk"
)
add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../gtk"
  "${CMAKE_CURRENT_BINARY_DIR}/image-gtk"
)

add_executable(image_gtk_showcase main.cpp)
target_link_libraries(image_gtk_showcase PRIVATE
  nv::image_gtk
  nv::backend_gtk
  nv::media_fit_cxx
  nv::host_test_support
  PkgConfig::GTK4
)
nv_set_desktop_warnings(image_gtk_showcase)

enable_testing()
add_test(
  NAME image_gtk_self_test
  COMMAND image_gtk_showcase --self-test
)
