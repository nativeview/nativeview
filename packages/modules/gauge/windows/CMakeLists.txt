cmake_minimum_required(VERSION 3.20)
project(nv_gauge_windows LANGUAGES C CXX)

# C++20 `nv.gauge` Windows leaf: Direct2D `WinPaintComponent` plugin (`NvWinD2DGauge.cpp`) plus
# the header-only Adaptive Cards 1.5 helper (reusing `nv::gauge_cxx`, zero `nv::runtime` dep).
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_ensure_abi_codegen()

if(NOT TARGET nv::gauge_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_gauge_cxx")
endif()

nv_define_desktop_component_module(
  TARGET nv_gauge_windows ALIAS nv::gauge_windows TOOLKIT WINDOWS
  SOURCES NvWinD2DGauge.cpp LIBS nv::gauge_cxx WIN32_LIBS d2d1 dwrite
)

option(NV_GAUGE_WINDOWS_BUILD_TESTS "Build the nv_gauge_windows test suite" ${PROJECT_IS_TOP_LEVEL})
if(NV_GAUGE_WINDOWS_BUILD_TESTS)
  enable_testing()
  if(MSVC)
    set(_nv_win_warnings /W4 /WX /utf-8 /Zc:__cplusplus /permissive- $<$<COMPILE_LANGUAGE:CXX>:/EHsc>)
  else()
    set(_nv_win_warnings -Wall -Wextra -Werror -pedantic -Wconversion -Wsign-conversion -Wshadow)
  endif()

  add_executable(nv_gauge_windows_test tests/test_gauge_adaptive_card.cpp)
  set_target_properties(nv_gauge_windows_test PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nv_gauge_windows_test PRIVATE nv::gauge_windows)
  target_compile_options(nv_gauge_windows_test PRIVATE ${_nv_win_warnings})
  add_test(NAME nv_gauge_windows COMMAND nv_gauge_windows_test)

  set(_hdr_tu "${CMAKE_CURRENT_BINARY_DIR}/header_check_gauge_windows.cpp")
  file(WRITE "${_hdr_tu}" "#include <nv/gauge/windows/adaptive_card.hpp>\n#include <nv/gauge/windows/gauge_paint_component.hpp>\n")
  add_library(nv_gauge_windows_hdr_check OBJECT "${_hdr_tu}")
  set_target_properties(nv_gauge_windows_hdr_check PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nv_gauge_windows_hdr_check PRIVATE nv::gauge_windows)
  target_compile_options(nv_gauge_windows_hdr_check PRIVATE ${_nv_win_warnings})
endif()
