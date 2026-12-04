cmake_minimum_required(VERSION 3.20)
project(nve_progress_windows LANGUAGES C CXX)

# C++20 `nve.progress` Windows leaf: Direct2D `WinPaintComponent` plugin (`NveWinD2DProgress.cpp`)
# plus the header-only Adaptive Cards 1.5 helper (reusing `nve::progress_cxx`).
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
nve_ensure_abi_codegen()

if(NOT TARGET nve::progress_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nve_progress_cxx")
endif()

nve_define_desktop_component_module(
  TARGET nve_progress_windows ALIAS nve::progress_windows TOOLKIT WINDOWS
  SOURCES NveWinD2DProgress.cpp LIBS nve::progress_cxx WIN32_LIBS d2d1
)

option(NVE_PROGRESS_WINDOWS_BUILD_TESTS "Build the nve_progress_windows test suite" ${PROJECT_IS_TOP_LEVEL})
if(NVE_PROGRESS_WINDOWS_BUILD_TESTS)
  enable_testing()
  if(MSVC)
    set(_nve_win_warnings /W4 /WX /utf-8 /Zc:__cplusplus /permissive- $<$<COMPILE_LANGUAGE:CXX>:/EHsc>)
  else()
    set(_nve_win_warnings -Wall -Wextra -Werror -pedantic -Wconversion -Wsign-conversion -Wshadow)
  endif()

  add_executable(nve_progress_windows_test tests/test_progress_adaptive_card.cpp)
  set_target_properties(nve_progress_windows_test PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nve_progress_windows_test PRIVATE nve::progress_windows)
  target_compile_options(nve_progress_windows_test PRIVATE ${_nve_win_warnings})
  add_test(NAME nve_progress_windows COMMAND nve_progress_windows_test)

  set(_hdr_tu "${CMAKE_CURRENT_BINARY_DIR}/header_check_progress_windows.cpp")
  file(WRITE "${_hdr_tu}" "#include <nve/progress/windows/adaptive_card.hpp>\n#include <nve/progress/windows/progress_paint_component.hpp>\n")
  add_library(nve_progress_windows_hdr_check OBJECT "${_hdr_tu}")
  set_target_properties(nve_progress_windows_hdr_check PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nve_progress_windows_hdr_check PRIVATE nve::progress_windows)
  target_compile_options(nve_progress_windows_hdr_check PRIVATE ${_nve_win_warnings})
endif()
