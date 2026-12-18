cmake_minimum_required(VERSION 3.24)
project(nv_filesystem_gtk_showcase LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

find_package(PkgConfig REQUIRED)
pkg_check_modules(GTK4 REQUIRED IMPORTED_TARGET gtk4)

set(NV_HOST_CXX_BUILD_TESTS OFF CACHE BOOL "" FORCE)
add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../../../core/host-cxx"
  "${CMAKE_CURRENT_BINARY_DIR}/host-cxx"
)

add_executable(filesystem_gtk_showcase
  main.cpp
  "${CMAKE_CURRENT_SOURCE_DIR}/../../gtk/Core.cpp"
)

target_include_directories(filesystem_gtk_showcase PRIVATE
  "${CMAKE_CURRENT_SOURCE_DIR}/.."
  "${CMAKE_CURRENT_SOURCE_DIR}/../../gtk/include"
  "${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/include"
  "${CMAKE_CURRENT_SOURCE_DIR}/../../../../../cxx/include"
)

target_link_libraries(filesystem_gtk_showcase PRIVATE
  nv_host_cxx
  nv_host_test_support
  PkgConfig::GTK4
)

if(NOT MSVC)
  target_compile_options(filesystem_gtk_showcase PRIVATE -Wall -Wextra -Werror)
endif()

enable_testing()
add_test(
  NAME filesystem_gtk_self_test
  COMMAND filesystem_gtk_showcase --self-test
)
