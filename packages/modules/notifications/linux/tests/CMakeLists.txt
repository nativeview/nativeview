# Standalone C11 tests for the Linux notifications core. The state-model test is pure libc and
# runs on every POSIX host; the GVariant and private-bus tests need `gio-2.0` (and `dbus-daemon`),
# which Homebrew provides on macOS, so they also run there.
cmake_minimum_required(VERSION 3.24)
project(nv_notifications_linux_tests LANGUAGES C)

set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_C_EXTENSIONS OFF)

get_filename_component(NV_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../../.." ABSOLUTE)
include("${NV_REPO_ROOT}/cxx/cmake/NvCodegen.cmake")
nv_ensure_abi_codegen()

set(_mod "${CMAKE_CURRENT_SOURCE_DIR}/../..")
set(_includes
  "${_mod}/linux/include"
  "${_mod}/cxx/include"
  "${NV_REPO_ROOT}/packages/core/host-cxx/include")
set(_model_sources ../request.c ../tracker.c ../scheduler.c)
set(_gio_sources
  ../core.c ../deliver.c ../freedesktop.c ../portal.c ../desktop.c ../unified_push.c
  ../connector.c ../files.c ${_model_sources})

set(_flags -Wall -Wextra -Werror -Wshadow -Wstrict-prototypes)
set(_sanitize "")
include(CheckCSourceCompiles)
set(CMAKE_REQUIRED_FLAGS "-fsanitize=address,undefined")
set(CMAKE_REQUIRED_LINK_OPTIONS "-fsanitize=address,undefined")
check_c_source_compiles("int main(void) { return 0; }" NV_NOTIF_LINUX_HAS_SANITIZERS)
unset(CMAKE_REQUIRED_FLAGS)
unset(CMAKE_REQUIRED_LINK_OPTIONS)
if(NV_NOTIF_LINUX_HAS_SANITIZERS)
  set(_sanitize -fsanitize=address,undefined -fno-sanitize-recover=all -fno-omit-frame-pointer)
endif()

function(nv_notif_linux_test name)
  cmake_parse_arguments(ARG "" "" "SOURCES;LIBS;DEFINES" ${ARGN})
  add_executable(${name} ${ARG_SOURCES})
  target_include_directories(${name} PRIVATE ${_includes})
  target_compile_definitions(${name} PRIVATE _POSIX_C_SOURCE=200809L ${ARG_DEFINES})
  target_compile_options(${name} PRIVATE ${_flags} ${_sanitize})
  target_link_options(${name} PRIVATE ${_sanitize})
  find_package(Threads REQUIRED)
  target_link_libraries(${name} PRIVATE Threads::Threads ${ARG_LIBS})
endfunction()

enable_testing()

nv_notif_linux_test(nv_notifications_linux_model_test SOURCES model.c ${_model_sources})
add_test(NAME notifications_linux_model COMMAND nv_notifications_linux_model_test)

find_package(PkgConfig QUIET)
if(PkgConfig_FOUND)
  pkg_check_modules(NV_NOTIF_GIO QUIET IMPORTED_TARGET gio-2.0)
endif()
if(NOT TARGET PkgConfig::NV_NOTIF_GIO)
  message(STATUS "gio-2.0 not found: skipping notifications Linux D-Bus tests")
  return()
endif()

nv_notif_linux_test(nv_notifications_linux_dbus_test
  SOURCES dbus.c ${_gio_sources}
  LIBS PkgConfig::NV_NOTIF_GIO
  DEFINES NV_NOTIFICATIONS_LINUX_HAS_GIO=1)
add_test(NAME notifications_linux_dbus COMMAND nv_notifications_linux_dbus_test)

find_program(NV_DBUS_DAEMON dbus-daemon)
if(NOT NV_DBUS_DAEMON)
  message(STATUS "dbus-daemon not found: skipping notifications Linux private-bus test")
  return()
endif()
nv_notif_linux_test(nv_notifications_linux_bus_test
  SOURCES bus.c mock.c ${_gio_sources}
  LIBS PkgConfig::NV_NOTIF_GIO
  DEFINES NV_NOTIFICATIONS_LINUX_HAS_GIO=1)
add_test(NAME notifications_linux_bus COMMAND nv_notifications_linux_bus_test)
set_tests_properties(notifications_linux_bus PROPERTIES TIMEOUT 120)

nv_notif_linux_test(nv_notifications_linux_lifecycle_test
  SOURCES lifecycle.c mock.c ${_gio_sources}
  LIBS PkgConfig::NV_NOTIF_GIO
  DEFINES NV_NOTIFICATIONS_LINUX_HAS_GIO=1)
add_test(NAME notifications_linux_lifecycle COMMAND nv_notifications_linux_lifecycle_test)
set_tests_properties(notifications_linux_lifecycle PROPERTIES TIMEOUT 180)
