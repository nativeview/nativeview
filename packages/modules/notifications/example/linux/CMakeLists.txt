cmake_minimum_required(VERSION 3.24)
project(nv_notifications_linux_showcase LANGUAGES C CXX)

set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_C_EXTENSIONS OFF)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

find_package(Threads REQUIRED)
find_package(PkgConfig REQUIRED)
pkg_check_modules(GTK4 REQUIRED IMPORTED_TARGET gtk4)
pkg_check_modules(GIO REQUIRED IMPORTED_TARGET gio-2.0)

set(NV_HOST_CXX_BUILD_TESTS OFF CACHE BOOL "" FORCE)
add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../../../core/host-cxx"
  "${CMAKE_CURRENT_BINARY_DIR}/host-cxx"
)

set(_core "${CMAKE_CURRENT_SOURCE_DIR}/../../linux")
add_executable(notifications_linux_showcase
  main.cpp
  probes.cpp
  "${_core}/core.c" "${_core}/deliver.c" "${_core}/freedesktop.c" "${_core}/portal.c"
  "${_core}/desktop.c" "${_core}/unified_push.c" "${_core}/connector.c" "${_core}/request.c"
  "${_core}/tracker.c" "${_core}/scheduler.c" "${_core}/files.c" "${_core}/Core.cpp"
)

target_compile_definitions(notifications_linux_showcase PRIVATE
  NV_NOTIFICATIONS_LINUX_HAS_GIO=1
)

target_include_directories(notifications_linux_showcase PRIVATE
  "${CMAKE_CURRENT_SOURCE_DIR}/../../linux/include"
  "${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/include"
)

target_link_libraries(notifications_linux_showcase PRIVATE
  nv_host_cxx
  nv::host_test_support
  PkgConfig::GTK4
  PkgConfig::GIO
  Threads::Threads
)

if(NOT MSVC)
  target_compile_options(notifications_linux_showcase PRIVATE -Wall -Wextra -Werror)
endif()

enable_testing()
add_test(
  NAME notifications_linux_self_test
  COMMAND notifications_linux_showcase --self-test
)
set_tests_properties(notifications_linux_self_test PROPERTIES
  ENVIRONMENT "DBUS_SESSION_BUS_ADDRESS=disabled:;XDG_RUNTIME_DIR=;DISPLAY="
)
