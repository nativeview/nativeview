cmake_minimum_required(VERSION 3.24)
project(nv_notifications_cxx LANGUAGES C CXX)

# Portable (every OS) unit tests for the notifications C cores' OS-independent logic.

set(NV_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../..")
include("${NV_REPO_ROOT}/cxx/cmake/NvCodegen.cmake")
nv_ensure_abi_codegen()

if(NOT TARGET nv::host_cxx)
  add_subdirectory("${NV_REPO_ROOT}/packages/core/host-cxx" "${CMAKE_CURRENT_BINARY_DIR}/nv_host_cxx")
endif()

enable_testing()
set(_nv_notif_sanitize "")
if(NOT MSVC)
  include(CheckCSourceCompiles)
  set(CMAKE_REQUIRED_FLAGS "-fsanitize=address,undefined")
  set(CMAKE_REQUIRED_LINK_OPTIONS "-fsanitize=address,undefined")
  check_c_source_compiles("int main(void) { return 0; }" NV_NOTIFICATIONS_HAS_SANITIZERS)
  unset(CMAKE_REQUIRED_FLAGS)
  unset(CMAKE_REQUIRED_LINK_OPTIONS)
  if(NV_NOTIFICATIONS_HAS_SANITIZERS)
    set(_nv_notif_sanitize -fsanitize=address,undefined -fno-sanitize-recover=all -fno-omit-frame-pointer)
  endif()
endif()

# Portable C11 tests of the Windows core's OS-independent logic (strict warnings, ASan/UBSan off
# MSVC). `nv_notifications_c_test(nv_<x>_test <sources>...)` registers the CTest `<x>_test`.
function(nv_notifications_c_test name)
  add_executable(${name} ${ARGN})
  set_target_properties(${name} PROPERTIES C_STANDARD 11 C_STANDARD_REQUIRED ON C_EXTENSIONS OFF)
  target_include_directories(${name} PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/include")
  target_link_libraries(${name} PRIVATE nv::host_cxx)
  if(MSVC)
    target_compile_options(${name} PRIVATE /utf-8 /W4 /WX)
  else()
    target_compile_options(${name} PRIVATE
      -Wall -Wextra -Werror -pedantic -Wstrict-prototypes -Wconversion -Wsign-conversion -Wshadow
      ${_nv_notif_sanitize})
    target_link_options(${name} PRIVATE ${_nv_notif_sanitize})
  endif()
  string(REGEX REPLACE "^nv_(.*)_test$" "\\1_test" _test "${name}")
  add_test(NAME ${_test} COMMAND ${name})
endfunction()

set(_nv_win_toast_sources ../windows/toast_xml.c ../windows/toast_args.c ../windows/validate.c)

# Toast XML payloads, activation arguments, history extraction, tag hashing, trigger resolution,
# local file URIs, and registration validation.
nv_notifications_c_test(nv_notifications_toast_xml_test
  ${_nv_win_toast_sources} ../windows/tests/toast_xml.c)
# Calendar triggers resolve in local time: cover a DST zone, a half-hour zone, and UTC.
foreach(_tz Europe/Berlin Australia/Lord_Howe UTC)
  string(REPLACE "/" "_" _tz_name "${_tz}")
  add_test(NAME notifications_toast_xml_test_${_tz_name} COMMAND nv_notifications_toast_xml_test)
  set_tests_properties(notifications_toast_xml_test_${_tz_name} PROPERTIES ENVIRONMENT "TZ=${_tz}")
endforeach()

# Show-request / toast-registration validation and local file URIs.
nv_notifications_c_test(nv_notifications_win_validate_test
  ${_nv_win_toast_sources} ../windows/tests/validate.c)

# WNS raw push payload decoding (JSON fields, sanitization, bounds, randomized inputs).
nv_notifications_c_test(nv_notifications_win_push_payload_test
  ../windows/push_payload.c ../windows/tests/push_payload.c)

find_package(Threads REQUIRED)

# C++ tests over `cxx/include/nv/notifications/*.hpp` (warnings as errors, ASan/UBSan off MSVC).
function(nv_notifications_cxx_test name source)
  add_executable(${name} ${source})
  set_target_properties(${name} PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_include_directories(${name} PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/include")
  target_link_libraries(${name} PRIVATE nv::host_cxx Threads::Threads ${ARGN})
  if(MSVC)
    target_compile_options(${name} PRIVATE /utf-8 /W4 /WX /Zc:__cplusplus /permissive- /EHsc)
  else()
    target_compile_options(${name} PRIVATE
      -Wall -Wextra -Werror -Wconversion -Wshadow ${_nv_notif_sanitize})
    target_link_options(${name} PRIVATE ${_nv_notif_sanitize})
  endif()
  string(REGEX REPLACE "^nv_(.*)_test$" "\\1_test" _test "${name}")
  add_test(NAME ${_test} COMMAND ${name})
  # Sink-barrier stress tests block on condition variables: a regression must fail, not hang.
  set_tests_properties(${_test} PROPERTIES TIMEOUT 60)
endfunction()

# `PendingEventRing::push_record` normalization (`queues.rs` parity).
nv_notifications_cxx_test(nv_notifications_event_ring_test tests/event_ring.cpp)
# Validation / sanitization parity, the sink drain barrier and backlog replay, cancel tracking.
nv_notifications_cxx_test(nv_notifications_host_helpers_test tests/host_helpers.cpp)

# `AppleNotificationsHost` on an unbundled CLI, through the module's own Apple leaf target.
if(APPLE)
  enable_language(OBJC OBJCXX)
  if(NOT TARGET nv::notifications_apple)
    add_subdirectory(.. notifications-module)
  endif()
  nv_notifications_cxx_test(nv_notifications_apple_host_test tests/apple_host.cpp
    nv::notifications_apple)
endif()

# Linux core state-model, GVariant, and private-bus tests (`linux/tests/`).
if(NOT WIN32)
  add_subdirectory(../linux/tests linux-tests)
endif()
