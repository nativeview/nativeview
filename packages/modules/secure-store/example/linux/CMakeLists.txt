cmake_minimum_required(VERSION 3.20)
project(nativeview_secure_store_linux_showcase LANGUAGES C CXX)

set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

find_package(PkgConfig REQUIRED)
pkg_check_modules(GTK4 REQUIRED IMPORTED_TARGET gtk4)
pkg_check_modules(GIO REQUIRED IMPORTED_TARGET gio-2.0)

add_subdirectory("../../../../core/host-cxx" "${CMAKE_CURRENT_BINARY_DIR}/host-cxx")

add_executable(secure_store_linux_showcase
  main.cpp
  ../../linux/core.c
  ../../linux/Core.cpp
)

target_include_directories(secure_store_linux_showcase PRIVATE
  "${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/include"
  "${CMAKE_CURRENT_SOURCE_DIR}/../../linux/include"
)

target_compile_definitions(secure_store_linux_showcase PRIVATE
  NV_SECURE_STORE_LINUX_HAS_GIO=1
)

target_link_libraries(secure_store_linux_showcase PRIVATE
  nv_host_cxx
  nv_host_test_support
  PkgConfig::GTK4
  PkgConfig::GIO
)

if(CMAKE_CXX_COMPILER_ID MATCHES "Clang|GNU")
  target_compile_options(secure_store_linux_showcase PRIVATE -Wall -Wextra -Werror)
endif()

enable_testing()
add_test(
  NAME secure_store_linux_self_test
  COMMAND $<TARGET_FILE:secure_store_linux_showcase> --self-test
)
set_tests_properties(secure_store_linux_self_test PROPERTIES
  ENVIRONMENT "DBUS_SESSION_BUS_ADDRESS=disabled:;XDG_RUNTIME_DIR=;DISPLAY="
)
