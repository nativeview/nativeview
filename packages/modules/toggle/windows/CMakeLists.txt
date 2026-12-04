cmake_minimum_required(VERSION 3.20)
project(nve_toggle_windows LANGUAGES C CXX)

# C++20 `nve.toggle` Windows leaf: Direct2D `WinPaintComponent` plugin (`NveWinD2DToggle.cpp`) plus
# the header-only Adaptive Cards 1.5 helper (reusing `nve::toggle_cxx`, zero `nve::runtime` dep).
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
nve_ensure_abi_codegen()

if(NOT TARGET nve::toggle_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nve_toggle_cxx")
endif()

nve_define_desktop_component_module(
  TARGET nve_toggle_windows ALIAS nve::toggle_windows TOOLKIT WINDOWS
  SOURCES NveWinD2DToggle.cpp LIBS nve::toggle_cxx WIN32_LIBS d2d1
)

option(NVE_TOGGLE_WINDOWS_BUILD_TESTS "Build the nve_toggle_windows test suite" ${PROJECT_IS_TOP_LEVEL})
if(NVE_TOGGLE_WINDOWS_BUILD_TESTS)
  enable_testing()
  if(MSVC)
    set(_nve_win_warnings /W4 /WX /utf-8 /Zc:__cplusplus /permissive- $<$<COMPILE_LANGUAGE:CXX>:/EHsc>)
  else()
    set(_nve_win_warnings -Wall -Wextra -Werror -pedantic -Wconversion -Wsign-conversion -Wshadow)
  endif()

  add_executable(nve_toggle_windows_test tests/test_toggle_adaptive_card.cpp)
  set_target_properties(nve_toggle_windows_test PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nve_toggle_windows_test PRIVATE nve::toggle_windows)
  target_compile_options(nve_toggle_windows_test PRIVATE ${_nve_win_warnings})
  add_test(NAME nve_toggle_windows COMMAND nve_toggle_windows_test)

  set(_hdr_tu "${CMAKE_CURRENT_BINARY_DIR}/header_check_toggle_windows.cpp")
  file(WRITE "${_hdr_tu}" "#include <nve/toggle/windows/adaptive_card.hpp>\n#include <nve/toggle/windows/toggle_paint_component.hpp>\n")
  add_library(nve_toggle_windows_hdr_check OBJECT "${_hdr_tu}")
  set_target_properties(nve_toggle_windows_hdr_check PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nve_toggle_windows_hdr_check PRIVATE nve::toggle_windows)
  target_compile_options(nve_toggle_windows_hdr_check PRIVATE ${_nve_win_warnings})
endif()
