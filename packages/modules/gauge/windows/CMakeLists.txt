cmake_minimum_required(VERSION 3.20)
project(nve_gauge_windows LANGUAGES C CXX)

# Header-only C++20 `nve.gauge` Windows / Adaptive Cards 1.5 leaf.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveCodegen.cmake")
nve_ensure_abi_codegen()

if(NOT TARGET nve_gauge_windows)
  add_library(nve_gauge_windows INTERFACE)
  add_library(nve::gauge_windows ALIAS nve_gauge_windows)
  target_include_directories(nve_gauge_windows INTERFACE
    "${CMAKE_CURRENT_SOURCE_DIR}/include"
    "${CMAKE_CURRENT_SOURCE_DIR}/../cxx/include")
  target_link_libraries(nve_gauge_windows INTERFACE nve::host_cxx)
  target_compile_features(nve_gauge_windows INTERFACE cxx_std_20)
endif()

option(NVE_GAUGE_WINDOWS_BUILD_TESTS "Build the nve_gauge_windows test suite" ${PROJECT_IS_TOP_LEVEL})
if(NVE_GAUGE_WINDOWS_BUILD_TESTS)
  enable_testing()
  if(MSVC)
    set(_nve_win_warnings /W4 /WX /utf-8 /Zc:__cplusplus /permissive- $<$<COMPILE_LANGUAGE:CXX>:/EHsc>)
  else()
    set(_nve_win_warnings -Wall -Wextra -Werror -pedantic -Wconversion -Wsign-conversion -Wshadow)
  endif()

  add_executable(nve_gauge_windows_test tests/test_gauge_adaptive_card.cpp)
  set_target_properties(nve_gauge_windows_test PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nve_gauge_windows_test PRIVATE nve::gauge_windows)
  target_compile_options(nve_gauge_windows_test PRIVATE ${_nve_win_warnings})
  add_test(NAME nve_gauge_windows COMMAND nve_gauge_windows_test)

  set(_hdr_tu "${CMAKE_CURRENT_BINARY_DIR}/header_check_gauge_windows.cpp")
  file(WRITE "${_hdr_tu}" "#include <nve/gauge/windows/adaptive_card.hpp>\n")
  add_library(nve_gauge_windows_hdr_check OBJECT "${_hdr_tu}")
  set_target_properties(nve_gauge_windows_hdr_check PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nve_gauge_windows_hdr_check PRIVATE nve::gauge_windows)
  target_compile_options(nve_gauge_windows_hdr_check PRIVATE ${_nve_win_warnings})
endif()
