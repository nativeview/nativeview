cmake_minimum_required(VERSION 3.20)
project(nve_date_text_windows LANGUAGES C CXX)

# Header-only C++20 `nve.date_text` Windows / Adaptive Cards 1.5 leaf.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveCodegen.cmake")
nve_ensure_abi_codegen()

if(NOT TARGET nve_date_text_windows)
  add_library(nve_date_text_windows INTERFACE)
  add_library(nve::date_text_windows ALIAS nve_date_text_windows)
  target_include_directories(nve_date_text_windows INTERFACE
    "${CMAKE_CURRENT_SOURCE_DIR}/include"
    "${CMAKE_CURRENT_SOURCE_DIR}/../cxx/include")
  target_link_libraries(nve_date_text_windows INTERFACE nve::host_cxx)
  target_compile_features(nve_date_text_windows INTERFACE cxx_std_20)
endif()

option(NVE_DATE_TEXT_WINDOWS_BUILD_TESTS "Build the nve_date_text_windows test suite" ${PROJECT_IS_TOP_LEVEL})
if(NVE_DATE_TEXT_WINDOWS_BUILD_TESTS)
  enable_testing()
  if(MSVC)
    set(_nve_win_warnings /W4 /WX /utf-8 /Zc:__cplusplus /permissive- $<$<COMPILE_LANGUAGE:CXX>:/EHsc>)
  else()
    set(_nve_win_warnings -Wall -Wextra -Werror -pedantic -Wconversion -Wsign-conversion -Wshadow)
  endif()

  add_executable(nve_date_text_windows_test tests/test_date_text_adaptive_card.cpp)
  set_target_properties(nve_date_text_windows_test PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nve_date_text_windows_test PRIVATE nve::date_text_windows)
  target_compile_options(nve_date_text_windows_test PRIVATE ${_nve_win_warnings})
  add_test(NAME nve_date_text_windows COMMAND nve_date_text_windows_test)

  set(_hdr_tu "${CMAKE_CURRENT_BINARY_DIR}/header_check_date_text_windows.cpp")
  file(WRITE "${_hdr_tu}" "#include <nve/date_text/windows/adaptive_card.hpp>\n")
  add_library(nve_date_text_windows_hdr_check OBJECT "${_hdr_tu}")
  set_target_properties(nve_date_text_windows_hdr_check PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nve_date_text_windows_hdr_check PRIVATE nve::date_text_windows)
  target_compile_options(nve_date_text_windows_hdr_check PRIVATE ${_nve_win_warnings})
endif()
