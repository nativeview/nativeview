cmake_minimum_required(VERSION 3.20)
project(nv_progress_windows LANGUAGES C CXX)

# C++20 `nv.progress` Windows leaf: Direct2D `WinPaintComponent` plugin (`D2D.cpp`)
# plus the header-only Adaptive Cards 1.5 helper (reusing `nv::progress_cxx`).
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_ensure_abi_codegen()

if(NOT TARGET nv::progress_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_progress_cxx")
endif()

nv_define_desktop_component_module(
  TARGET nv_progress_windows ALIAS nv::progress_windows TOOLKIT WINDOWS
  SOURCES Component.cpp Control.cpp D2D.cpp LIBS nv::progress_cxx
  WIN32_LIBS comctl32 user32 gdi32 d2d1 uxtheme
)

option(NV_PROGRESS_WINDOWS_BUILD_TESTS "Build the nv_progress_windows test suite" ${PROJECT_IS_TOP_LEVEL})
if(NV_PROGRESS_WINDOWS_BUILD_TESTS)
  enable_testing()
  if(MSVC)
    set(_nv_win_warnings /W4 /WX /utf-8 /Zc:__cplusplus /permissive- $<$<COMPILE_LANGUAGE:CXX>:/EHsc>)
  else()
    set(_nv_win_warnings -Wall -Wextra -Werror -pedantic -Wconversion -Wsign-conversion -Wshadow)
  endif()

  add_executable(nv_progress_windows_test tests/adaptive_card.cpp)
  set_target_properties(nv_progress_windows_test PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nv_progress_windows_test PRIVATE nv::progress_windows)
  target_compile_options(nv_progress_windows_test PRIVATE ${_nv_win_warnings})
  add_test(NAME nv_progress_windows COMMAND nv_progress_windows_test)

  set(_hdr_tu "${CMAKE_CURRENT_BINARY_DIR}/header_check_progress_windows.cpp")
  file(WRITE "${_hdr_tu}" "#include <nv/progress/windows/adaptive_card.hpp>\n#include <nv/progress/windows/component.hpp>\n#include <nv/progress/windows/paint_component.hpp>\n")
  add_library(nv_progress_windows_hdr_check OBJECT "${_hdr_tu}")
  set_target_properties(nv_progress_windows_hdr_check PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nv_progress_windows_hdr_check PRIVATE nv::progress_windows)
  target_compile_options(nv_progress_windows_hdr_check PRIVATE ${_nv_win_warnings})
endif()
