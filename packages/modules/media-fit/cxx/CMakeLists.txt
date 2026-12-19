cmake_minimum_required(VERSION 3.24)
project(nv_media_fit_cxx LANGUAGES C CXX)

# Header-only C/C++20 `nativeview-media-fit` leaf: generated `ImageFit` / `ImageSampling` value sets
# (`nv_media_fit_values.generated.h`), pure placement math (`nv/media_fit/placement.hpp`), and
# Direct-FFI `nv::hybrid::MediaFitClient` (`nv/media_fit/MediaFitHybridSpec.generated.hpp`).
set(NV_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../..")
include("${NV_REPO_ROOT}/cxx/cmake/NvModuleCxx.cmake")
nv_define_cxx_abi_target(NAME media_fit INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")

if(PROJECT_IS_TOP_LEVEL)
  set(CMAKE_CXX_STANDARD 20)
  set(CMAKE_CXX_STANDARD_REQUIRED ON)
  enable_testing()

  add_executable(nv_media_fit_cxx_test tests/behavior.cpp)
  if(MSVC)
    target_compile_options(nv_media_fit_cxx_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX)
  else()
    target_compile_options(nv_media_fit_cxx_test PRIVATE -Wall -Wextra -Werror)
  endif()
  target_link_libraries(nv_media_fit_cxx_test PRIVATE nv::media_fit_cxx)
  target_compile_definitions(nv_media_fit_cxx_test PRIVATE
    NV_MEDIA_FIT_FRAMING_FIXTURE="${CMAKE_CURRENT_SOURCE_DIR}/../tests/golden/framing.txt")
  add_test(NAME media_fit_cxx_test COMMAND nv_media_fit_cxx_test)

  if(NOT TARGET nv::host_cxx)
    add_subdirectory("${NV_REPO_ROOT}/packages/core/host-cxx" "${CMAKE_CURRENT_BINARY_DIR}/nv_host_cxx")
  endif()
  include("${NV_REPO_ROOT}/cxx/cmake/NvRustModule.cmake")
  nv_add_rust_module(
    TARGET nv_media_fit_lib
    ALIAS nv::media_fit_lib
    PACKAGE nativeview-media-fit
    LIB_STEM nativeview_media_fit
  )

  add_executable(nv_media_fit_client_test tests/client_test.cpp)
  if(MSVC)
    target_compile_options(nv_media_fit_client_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX)
  else()
    target_compile_options(nv_media_fit_client_test PRIVATE -Wall -Wextra -Werror)
  endif()
  target_include_directories(nv_media_fit_client_test PRIVATE
    "${NV_REPO_ROOT}/packages/core/host-cxx/tests/support/include")
  target_link_libraries(nv_media_fit_client_test PRIVATE nv::media_fit_cxx nv::host_cxx nv::media_fit_lib nv::runtime_shared)
  if(UNIX AND NOT APPLE)
    target_link_libraries(nv_media_fit_client_test PRIVATE dl)
  endif()
  add_test(NAME media_fit_client_test COMMAND nv_media_fit_client_test)
endif()
