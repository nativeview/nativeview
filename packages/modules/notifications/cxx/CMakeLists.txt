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

# `windows/toast_xml.c` + `toast_args.c` + `validate.c`: toast XML payloads, activation
# arguments, history extraction, tag hashing, trigger resolution, local file URIs, and
# registration validation.
add_executable(nv_notifications_toast_xml_test
  ../windows/toast_xml.c
  ../windows/toast_args.c
  ../windows/validate.c
  ../windows/tests/toast_xml.c
)
set_target_properties(nv_notifications_toast_xml_test PROPERTIES
  C_STANDARD 11 C_STANDARD_REQUIRED ON C_EXTENSIONS OFF)
target_include_directories(nv_notifications_toast_xml_test PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/include")
target_link_libraries(nv_notifications_toast_xml_test PRIVATE nv::host_cxx)
if(MSVC)
  target_compile_options(nv_notifications_toast_xml_test PRIVATE /utf-8 /W4 /WX)
else()
  target_compile_options(nv_notifications_toast_xml_test PRIVATE
    -Wall -Wextra -Werror -pedantic -Wstrict-prototypes -Wconversion -Wsign-conversion -Wshadow
    ${_nv_notif_sanitize})
  target_link_options(nv_notifications_toast_xml_test PRIVATE ${_nv_notif_sanitize})
endif()
add_test(NAME notifications_toast_xml_test COMMAND nv_notifications_toast_xml_test)
# Calendar triggers resolve in local time: cover a DST zone, a half-hour zone, and UTC.
foreach(_tz Europe/Berlin Australia/Lord_Howe UTC)
  string(REPLACE "/" "_" _tz_name "${_tz}")
  add_test(NAME notifications_toast_xml_test_${_tz_name} COMMAND nv_notifications_toast_xml_test)
  set_tests_properties(notifications_toast_xml_test_${_tz_name} PROPERTIES ENVIRONMENT "TZ=${_tz}")
endforeach()

# `windows/validate.c`: show-request / toast-registration validation and local file URIs.
add_executable(nv_notifications_win_validate_test
  ../windows/toast_xml.c
  ../windows/toast_args.c
  ../windows/validate.c
  ../windows/tests/validate.c
)
set_target_properties(nv_notifications_win_validate_test PROPERTIES
  C_STANDARD 11 C_STANDARD_REQUIRED ON C_EXTENSIONS OFF)
target_include_directories(nv_notifications_win_validate_test PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/include")
target_link_libraries(nv_notifications_win_validate_test PRIVATE nv::host_cxx)
if(MSVC)
  target_compile_options(nv_notifications_win_validate_test PRIVATE /utf-8 /W4 /WX)
else()
  target_compile_options(nv_notifications_win_validate_test PRIVATE
    -Wall -Wextra -Werror -pedantic -Wstrict-prototypes -Wconversion -Wsign-conversion -Wshadow
    ${_nv_notif_sanitize})
  target_link_options(nv_notifications_win_validate_test PRIVATE ${_nv_notif_sanitize})
endif()
add_test(NAME notifications_win_validate_test COMMAND nv_notifications_win_validate_test)

# `cxx/include/nv/notifications/host_helpers.hpp`: event record normalization (`queues.rs` parity).
add_executable(nv_notifications_event_ring_test tests/event_ring.cpp)
set_target_properties(nv_notifications_event_ring_test PROPERTIES
  CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
target_include_directories(nv_notifications_event_ring_test PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/include")
target_link_libraries(nv_notifications_event_ring_test PRIVATE nv::host_cxx)
if(MSVC)
  target_compile_options(nv_notifications_event_ring_test PRIVATE /utf-8 /W4 /WX /Zc:__cplusplus /permissive- /EHsc)
else()
  target_compile_options(nv_notifications_event_ring_test PRIVATE
    -Wall -Wextra -Werror -Wconversion -Wshadow ${_nv_notif_sanitize})
  target_link_options(nv_notifications_event_ring_test PRIVATE ${_nv_notif_sanitize})
endif()
add_test(NAME notifications_event_ring_test COMMAND nv_notifications_event_ring_test)

# Linux core state-model, GVariant, and private-bus tests (`linux/tests/`).
add_subdirectory(../linux/tests linux-tests)
