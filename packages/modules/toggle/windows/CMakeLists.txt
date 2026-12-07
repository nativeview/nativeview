cmake_minimum_required(VERSION 3.20)
project(nv_toggle_windows LANGUAGES C CXX)

# C++20 `nv.toggle` Windows leaf: Direct2D `WinPaintComponent` plugin (`D2D.cpp`) plus
# the header-only Adaptive Cards 1.5 helper (reusing `nv::toggle_cxx`, zero `nv::runtime` dep).
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_ensure_abi_codegen()

if(NOT TARGET nv::toggle_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_toggle_cxx")
endif()

nv_define_desktop_component_module(
  TARGET nv_toggle_windows ALIAS nv::toggle_windows TOOLKIT WINDOWS
  SOURCES Component.cpp Control.cpp D2D.cpp LIBS nv::toggle_cxx
  WIN32_LIBS comctl32 user32 gdi32 d2d1
)

option(NV_TOGGLE_WINDOWS_BUILD_TESTS "Build the nv_toggle_windows test suite" ${PROJECT_IS_TOP_LEVEL})
if(NV_TOGGLE_WINDOWS_BUILD_TESTS)
  enable_testing()
  if(MSVC)
    set(_nv_win_warnings /W4 /WX /utf-8 /Zc:__cplusplus /permissive- $<$<COMPILE_LANGUAGE:CXX>:/EHsc>)
  else()
    set(_nv_win_warnings -Wall -Wextra -Werror -pedantic -Wconversion -Wsign-conversion -Wshadow)
  endif()

  add_executable(nv_toggle_windows_test tests/adaptive_card.cpp)
  set_target_properties(nv_toggle_windows_test PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nv_toggle_windows_test PRIVATE nv::toggle_windows)
  target_compile_options(nv_toggle_windows_test PRIVATE ${_nv_win_warnings})
  add_test(NAME nv_toggle_windows COMMAND nv_toggle_windows_test)

  set(_hdr_tu "${CMAKE_CURRENT_BINARY_DIR}/header_check_toggle_windows.cpp")
  file(WRITE "${_hdr_tu}" "#include <nv/toggle/windows/adaptive_card.hpp>\n#include <nv/toggle/windows/component.hpp>\n#include <nv/toggle/windows/paint_component.hpp>\n")
  add_library(nv_toggle_windows_hdr_check OBJECT "${_hdr_tu}")
  set_target_properties(nv_toggle_windows_hdr_check PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nv_toggle_windows_hdr_check PRIVATE nv::toggle_windows)
  target_compile_options(nv_toggle_windows_hdr_check PRIVATE ${_nv_win_warnings})
endif()
