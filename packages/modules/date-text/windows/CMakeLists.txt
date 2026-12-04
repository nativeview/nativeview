cmake_minimum_required(VERSION 3.20)
project(nv_date_text_windows LANGUAGES C CXX)

# C++20 `nv.date_text` Windows leaf: Direct2D/DirectWrite `WinPaintComponent` plugin
# (`NvWinD2DDateText.cpp`) plus the header-only Adaptive Cards 1.5 helper (`nv::date_text_cxx`).
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_ensure_abi_codegen()

if(NOT TARGET nv::date_text_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_date_text_cxx")
endif()

nv_define_desktop_component_module(
  TARGET nv_date_text_windows ALIAS nv::date_text_windows TOOLKIT WINDOWS
  SOURCES NvWinD2DDateText.cpp LIBS nv::date_text_cxx WIN32_LIBS d2d1 dwrite
)

option(NV_DATE_TEXT_WINDOWS_BUILD_TESTS "Build the nv_date_text_windows test suite" ${PROJECT_IS_TOP_LEVEL})
if(NV_DATE_TEXT_WINDOWS_BUILD_TESTS)
  enable_testing()
  if(MSVC)
    set(_nv_win_warnings /W4 /WX /utf-8 /Zc:__cplusplus /permissive- $<$<COMPILE_LANGUAGE:CXX>:/EHsc>)
  else()
    set(_nv_win_warnings -Wall -Wextra -Werror -pedantic -Wconversion -Wsign-conversion -Wshadow)
  endif()

  add_executable(nv_date_text_windows_test tests/test_date_text_adaptive_card.cpp)
  set_target_properties(nv_date_text_windows_test PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nv_date_text_windows_test PRIVATE nv::date_text_windows)
  target_compile_options(nv_date_text_windows_test PRIVATE ${_nv_win_warnings})
  add_test(NAME nv_date_text_windows COMMAND nv_date_text_windows_test)

  set(_hdr_tu "${CMAKE_CURRENT_BINARY_DIR}/header_check_date_text_windows.cpp")
  file(WRITE "${_hdr_tu}" "#include <nv/date_text/windows/adaptive_card.hpp>\n#include <nv/date_text/windows/date_text_paint_component.hpp>\n")
  add_library(nv_date_text_windows_hdr_check OBJECT "${_hdr_tu}")
  set_target_properties(nv_date_text_windows_hdr_check PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nv_date_text_windows_hdr_check PRIVATE nv::date_text_windows)
  target_compile_options(nv_date_text_windows_hdr_check PRIVATE ${_nv_win_warnings})
endif()
