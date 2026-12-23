cmake_minimum_required(VERSION 3.20)
project(nv_svg_cxx LANGUAGES C CXX)

# Header-only C++20 `nv.svg` leaf for native C++ hosts: generated table mirror, the generated
# `nv.res.svg_picture` reader, and the driver replaying pictures onto native path APIs.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")
nv_define_cxx_abi_target(NAME svg INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")

# Shared cross-host fixture (`native_paint.svgpic` + `.expect`) and its pixel checker, for host
# suites that render it natively (`#include <nv/svg/testing/native_fixture.hpp>`).
if(NOT TARGET nv_svg_cxx_fixture)
  add_library(nv_svg_cxx_fixture INTERFACE)
  add_library(nv::svg_cxx_fixture ALIAS nv_svg_cxx_fixture)
  target_include_directories(nv_svg_cxx_fixture INTERFACE "${CMAKE_CURRENT_SOURCE_DIR}/tests/include")
  target_compile_definitions(nv_svg_cxx_fixture INTERFACE
    NV_SVG_FIXTURE_DIR="${CMAKE_CURRENT_SOURCE_DIR}/../tests/fixtures")
  target_link_libraries(nv_svg_cxx_fixture INTERFACE nv_svg_cxx)
endif()

option(NV_SVG_CXX_BUILD_TESTS "Build the nv_svg_cxx test suite" ${PROJECT_IS_TOP_LEVEL})
if(NV_SVG_CXX_BUILD_TESTS)
  enable_testing()
  add_executable(nv_svg_picture_test tests/picture.cpp)
  set_target_properties(nv_svg_picture_test PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nv_svg_picture_test PRIVATE nv_svg_cxx_fixture)
  if(MSVC)
    target_compile_options(nv_svg_picture_test PRIVATE /W4 /WX /utf-8 /Zc:__cplusplus /permissive- /DNOMINMAX /DWIN32_LEAN_AND_MEAN)
  else()
    target_compile_options(nv_svg_picture_test PRIVATE -Wall -Wextra -Werror -pedantic -Wconversion -Wshadow)
  endif()
  add_test(NAME nv_svg_picture COMMAND nv_svg_picture_test)

  add_executable(nv_svg_player_test tests/player.cpp)
  set_target_properties(nv_svg_player_test PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nv_svg_player_test PRIVATE nv_svg_cxx_fixture)
  if(MSVC)
    target_compile_options(nv_svg_player_test PRIVATE /W4 /WX /utf-8 /Zc:__cplusplus /permissive- /DNOMINMAX /DWIN32_LEAN_AND_MEAN)
  else()
    target_compile_options(nv_svg_player_test PRIVATE -Wall -Wextra -Werror -pedantic -Wconversion -Wshadow)
  endif()
  add_test(NAME nv_svg_player COMMAND nv_svg_player_test)
endif()
