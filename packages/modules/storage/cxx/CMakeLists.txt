cmake_minimum_required(VERSION 3.24)
project(nv_storage_cxx LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

set(NV_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../..")
include("${NV_REPO_ROOT}/cxx/cmake/NvCodegen.cmake")
nv_ensure_abi_codegen()

if(NOT TARGET nv::host_cxx)
  add_subdirectory("${NV_REPO_ROOT}/packages/core/host-cxx" "${CMAKE_CURRENT_BINARY_DIR}/nv_host_cxx")
endif()

add_library(nv_storage_cxx INTERFACE)
target_include_directories(nv_storage_cxx INTERFACE "${CMAKE_CURRENT_SOURCE_DIR}/include")
target_link_libraries(nv_storage_cxx INTERFACE nv::host_cxx)

if(PROJECT_IS_TOP_LEVEL)
  enable_testing()
  include("${NV_REPO_ROOT}/cxx/cmake/NvRustModule.cmake")
  nv_add_rust_module(
    TARGET nv_storage_lib
    ALIAS nv::storage_lib
    PACKAGE nativeview-storage
    LIB_STEM nativeview_storage
  )

  add_executable(nv_storage_client_test tests/client_test.cpp)
  if(MSVC)
    target_compile_options(nv_storage_client_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX)
  else()
    target_compile_options(nv_storage_client_test PRIVATE -Wall -Wextra -Werror)
  endif()
  target_link_libraries(nv_storage_client_test PRIVATE nv_storage_cxx nv::storage_lib nv::runtime_shared)
  if(UNIX AND NOT APPLE)
    target_link_libraries(nv_storage_client_test PRIVATE dl)
  endif()
  add_test(NAME storage_client_test COMMAND nv_storage_client_test)
endif()
