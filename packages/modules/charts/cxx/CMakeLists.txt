cmake_minimum_required(VERSION 3.20)
project(nv_charts_cxx LANGUAGES C CXX)

# Header-only C++20 `nv.chart` leaf for native C++ hosts: generated table mirror,
# generated `nv.res.chart_spec` flat-op decoder, `ChartPalette`, and `ChartTable`.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")
nv_define_cxx_abi_target(NAME charts INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")

option(NV_CHARTS_CXX_BUILD_TESTS "Build the nv_charts_cxx test suite" ${PROJECT_IS_TOP_LEVEL})
if(NV_CHARTS_CXX_BUILD_TESTS)
  enable_testing()
  add_executable(nv_chart_spec_decode_test tests/spec_decode.cpp)
  set_target_properties(nv_chart_spec_decode_test PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nv_chart_spec_decode_test PRIVATE nv_charts_cxx)
  if(MSVC)
    target_compile_options(nv_chart_spec_decode_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX /DNOMINMAX /DWIN32_LEAN_AND_MEAN)
  else()
    target_compile_options(nv_chart_spec_decode_test PRIVATE -Wall -Wextra -Werror -pedantic -Wconversion -Wshadow)
  endif()
  add_test(NAME nv_chart_spec_decode COMMAND nv_chart_spec_decode_test)

  add_executable(nv_chart_layout_test tests/layout.cpp)
  set_target_properties(nv_chart_layout_test PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nv_chart_layout_test PRIVATE nv_charts_cxx)
  if(MSVC)
    target_compile_options(nv_chart_layout_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX /DNOMINMAX /DWIN32_LEAN_AND_MEAN)
  else()
    target_compile_options(nv_chart_layout_test PRIVATE -Wall -Wextra -Werror -pedantic -Wconversion -Wshadow)
  endif()
  add_test(NAME nv_chart_layout COMMAND nv_chart_layout_test)

  if(NOT TARGET nv::host_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../../core/host-cxx" "${CMAKE_CURRENT_BINARY_DIR}/nv_host_cxx")
  endif()
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvRustModule.cmake")
  nv_add_rust_module(
    TARGET nv_charts_lib
    ALIAS nv::charts_lib
    PACKAGE nativeview-charts
    LIB_STEM nativeview_charts
  )

  add_executable(nv_charts_client_test tests/client_test.cpp)
  set_target_properties(nv_charts_client_test PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  if(MSVC)
    target_compile_options(nv_charts_client_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX)
  else()
    target_compile_options(nv_charts_client_test PRIVATE -Wall -Wextra -Werror)
  endif()
  target_include_directories(nv_charts_client_test PRIVATE
    "${CMAKE_CURRENT_SOURCE_DIR}/../../../core/host-cxx/tests/support/include")
  target_link_libraries(nv_charts_client_test PRIVATE nv::charts_cxx nv::host_cxx nv::charts_lib nv::runtime_shared)
  if(UNIX AND NOT APPLE)
    target_link_libraries(nv_charts_client_test PRIVATE dl)
  endif()
  add_test(NAME nv_charts_client_test COMMAND nv_charts_client_test)
endif()
