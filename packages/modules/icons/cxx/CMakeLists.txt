cmake_minimum_required(VERSION 3.24)
project(nv_icons_cxx LANGUAGES C CXX)

# Header-only C/C++20 `nativeview-icons` leaf: Direct-FFI `nv::hybrid::IconsClient`
# (`nv/icons/IconsHybridSpec.generated.hpp`) + loadable Rust module target `nv::icons_lib`.
set(NV_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../..")
include("${NV_REPO_ROOT}/cxx/cmake/NvModuleCxx.cmake")
nv_define_cxx_abi_target(NAME icons INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")
target_compile_features(nv_icons_cxx INTERFACE cxx_std_20)

if(PROJECT_IS_TOP_LEVEL)
  set(CMAKE_CXX_STANDARD 20)
  set(CMAKE_CXX_STANDARD_REQUIRED ON)
  enable_testing()

  if(NOT TARGET nv::host_cxx)
    add_subdirectory("${NV_REPO_ROOT}/packages/core/host-cxx" "${CMAKE_CURRENT_BINARY_DIR}/nv_host_cxx")
  endif()
  include("${NV_REPO_ROOT}/cxx/cmake/NvRustModule.cmake")
  nv_add_rust_module(
    TARGET nv_icons_lib
    ALIAS nv::icons_lib
    PACKAGE nativeview-icons
    LIB_STEM nativeview_icons
  )

  add_executable(nv_icons_client_test tests/client_test.cpp)
  if(MSVC)
    target_compile_options(nv_icons_client_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX)
  else()
    target_compile_options(nv_icons_client_test PRIVATE -Wall -Wextra -Werror)
  endif()
  target_include_directories(nv_icons_client_test PRIVATE
    "${NV_REPO_ROOT}/packages/core/host-cxx/tests/support/include")
  target_link_libraries(nv_icons_client_test PRIVATE nv::icons_cxx nv::host_cxx nv::icons_lib nv::runtime_shared)
  if(UNIX AND NOT APPLE)
    target_link_libraries(nv_icons_client_test PRIVATE dl)
  endif()
  add_test(NAME icons_client_test COMMAND nv_icons_client_test)
endif()
