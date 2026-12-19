cmake_minimum_required(VERSION 3.24)
project(nv_query_cxx LANGUAGES C CXX)

# Header-only C/C++20 `nativeview-query` leaf: Direct-FFI `nv::hybrid::QueryClient`
# (`nv/query/QueryHybridSpec.generated.hpp`) backed by `nv::query_lib` + `nv::runtime_shared`.
set(NV_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../..")
include("${NV_REPO_ROOT}/cxx/cmake/NvModuleCxx.cmake")
nv_define_cxx_abi_target(NAME query INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")

if(PROJECT_IS_TOP_LEVEL)
  set(CMAKE_CXX_STANDARD 20)
  set(CMAKE_CXX_STANDARD_REQUIRED ON)
  enable_testing()

  if(NOT TARGET nv::host_cxx)
    add_subdirectory("${NV_REPO_ROOT}/packages/core/host-cxx" "${CMAKE_CURRENT_BINARY_DIR}/nv_host_cxx")
  endif()
  include("${NV_REPO_ROOT}/cxx/cmake/NvRustModule.cmake")
  nv_add_rust_module(
    TARGET nv_query_lib
    ALIAS nv::query_lib
    PACKAGE nativeview-query
    LIB_STEM nativeview_query
  )

  add_executable(nv_query_client_test tests/client_test.cpp)
  if(MSVC)
    target_compile_options(nv_query_client_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX)
  else()
    target_compile_options(nv_query_client_test PRIVATE -Wall -Wextra -Werror)
  endif()
  target_include_directories(nv_query_client_test PRIVATE
    "${NV_REPO_ROOT}/packages/core/host-cxx/tests/support/include")
  target_link_libraries(nv_query_client_test PRIVATE nv::query_cxx nv::host_cxx nv::query_lib nv::runtime_shared)
  if(UNIX AND NOT APPLE)
    target_link_libraries(nv_query_client_test PRIVATE dl)
  endif()
  add_test(NAME query_client_test COMMAND nv_query_client_test)
endif()
