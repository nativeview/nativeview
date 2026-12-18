cmake_minimum_required(VERSION 3.24)
project(nv_storage_cxx_showcase LANGUAGES C CXX)

set(NV_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../../..")
set(NV_HOST_CXX_BUILD_TESTS OFF CACHE BOOL "" FORCE)
add_subdirectory(
  "${NV_REPO_ROOT}/packages/core/host-cxx"
  "${CMAKE_CURRENT_BINARY_DIR}/host-cxx"
)

include("${NV_REPO_ROOT}/cxx/cmake/NvRustModule.cmake")
nv_add_rust_module(
  TARGET nv_storage_lib
  ALIAS nv::storage_lib
  PACKAGE nativeview-storage
  LIB_STEM nativeview_storage
)

add_executable(storage_cxx_showcase main.cpp)
set_target_properties(storage_cxx_showcase PROPERTIES
  CXX_STANDARD 20
  CXX_STANDARD_REQUIRED ON
  CXX_EXTENSIONS OFF
)

target_include_directories(storage_cxx_showcase PRIVATE
  "${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/include"
)

target_link_libraries(storage_cxx_showcase PRIVATE
  nv_host_cxx
  nv::storage_lib
  nv::runtime_shared
)

if(WIN32)
  add_custom_command(TARGET storage_cxx_showcase POST_BUILD
    COMMAND ${CMAKE_COMMAND} -E copy_if_different
      "$<TARGET_FILE:nv::storage_lib>"
      "$<TARGET_FILE:nv::runtime_shared>"
      "$<TARGET_FILE_DIR:storage_cxx_showcase>"
    COMMENT "Copying Direct-FFI DLLs beside storage_cxx_showcase"
  )
endif()

if(MSVC)
  target_compile_options(storage_cxx_showcase PRIVATE /W4 /WX /utf-8 /EHsc)
else()
  target_compile_options(storage_cxx_showcase PRIVATE
    -Wall -Wextra -Werror -pedantic -Wconversion -Wsign-conversion -Wshadow
  )
endif()

enable_testing()
add_test(
  NAME storage_cxx_self_test_memory
  COMMAND storage_cxx_showcase --self-test
)
add_test(
  NAME storage_cxx_self_test_memory_ignores_env
  COMMAND storage_cxx_showcase --self-test
)
set_tests_properties(storage_cxx_self_test_memory_ignores_env PROPERTIES
  ENVIRONMENT "NV_STORAGE_DATA_DIR=${CMAKE_CURRENT_BINARY_DIR}/unused-inherited-env-dir"
)
add_test(
  NAME storage_cxx_self_test_wal
  COMMAND storage_cxx_showcase --self-test --data-dir "${CMAKE_CURRENT_BINARY_DIR}/wal-test-dir"
)
