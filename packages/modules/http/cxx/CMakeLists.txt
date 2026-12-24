cmake_minimum_required(VERSION 3.24)
project(nv_http_cxx LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

set(NV_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../..")
include("${NV_REPO_ROOT}/cxx/cmake/NvCodegen.cmake")
nv_ensure_abi_codegen()

if(NOT TARGET nv::host_cxx)
  add_subdirectory("${NV_REPO_ROOT}/packages/core/host-cxx" "${CMAKE_CURRENT_BINARY_DIR}/nv_host_cxx")
endif()

add_library(nv_http_cxx INTERFACE)
target_include_directories(nv_http_cxx INTERFACE "${CMAKE_CURRENT_SOURCE_DIR}/include")
target_link_libraries(nv_http_cxx INTERFACE nv::host_cxx)

if(PROJECT_IS_TOP_LEVEL)
  enable_testing()
  include("${NV_REPO_ROOT}/cxx/cmake/NvRustModule.cmake")
  nv_add_rust_module(
    TARGET nv_http_lib
    ALIAS nv::http_lib
    PACKAGE nativeview-http
    LIB_STEM nativeview_http
  )

  foreach(test client sessions guide)
    add_executable(nv_http_${test}_test tests/${test}.cpp)
    if(MSVC)
      target_compile_options(nv_http_${test}_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX)
    else()
      target_compile_options(nv_http_${test}_test PRIVATE -Wall -Wextra -Werror)
    endif()
    target_link_libraries(nv_http_${test}_test PRIVATE nv_http_cxx nv::http_lib nv::runtime_shared)
    if(UNIX AND NOT APPLE)
      target_link_libraries(nv_http_${test}_test PRIVATE dl pthread)
    endif()
    add_test(NAME http_${test}_test COMMAND nv_http_${test}_test)
  endforeach()
endif()
