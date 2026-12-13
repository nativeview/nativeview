cmake_minimum_required(VERSION 3.24)
project(nv_assets_cxx LANGUAGES C CXX)

# Header-only `nv::assets_cxx`: the shared `asset://` path policy (`path.h`) and the
# desktop C++ file resolver (`file.hpp`) used by the GTK, Qt, and Windows image leaves.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")
nv_define_cxx_abi_target(NAME assets INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")
target_compile_features(nv_assets_cxx INTERFACE cxx_std_20)

if(PROJECT_IS_TOP_LEVEL)
  set(CMAKE_CXX_STANDARD 20)
  set(CMAKE_CXX_STANDARD_REQUIRED ON)
  enable_testing()
  add_executable(nv_asset_file_test tests/file.cpp)
  if(MSVC)
    target_compile_options(nv_asset_file_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX)
  else()
    target_compile_options(nv_asset_file_test PRIVATE -Wall -Wextra -Werror)
  endif()
  target_compile_definitions(nv_asset_file_test PRIVATE
    NV_ASSET_FIXTURE="${CMAKE_CURRENT_SOURCE_DIR}/../tests/fixtures/relative_paths.tsv"
    NV_ASSET_URI_FIXTURE="${CMAKE_CURRENT_SOURCE_DIR}/../tests/fixtures/uris.tsv")
  target_link_libraries(nv_asset_file_test PRIVATE nv::assets_cxx)
  add_test(NAME asset_file_test COMMAND nv_asset_file_test)

  add_executable(nv_asset_manifest_test tests/manifest.cpp)
  if(MSVC)
    target_compile_options(nv_asset_manifest_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX)
  else()
    target_compile_options(nv_asset_manifest_test PRIVATE -Wall -Wextra -Werror)
  endif()
  target_link_libraries(nv_asset_manifest_test PRIVATE nv::assets_cxx)
  add_test(NAME asset_manifest_test COMMAND nv_asset_manifest_test)
endif()
