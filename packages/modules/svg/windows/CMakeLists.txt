cmake_minimum_required(VERSION 3.20)
project(nv_svg_windows LANGUAGES C CXX)

# C++20 `nv.svg` Windows leaf: Direct2D `WinPaintComponent` plugin (`NvWinD2DSvg.cpp`) plus the
# header-only Adaptive Cards 1.5 helper (reusing `nv::svg_cxx`, zero `nv::runtime` dependency).
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_ensure_abi_codegen()

option(NV_SVG_WINDOWS_BUILD_TESTS "Build the nv_svg_windows test suite" ${PROJECT_IS_TOP_LEVEL})

if(NOT TARGET nv::svg_cxx OR (NV_SVG_WINDOWS_BUILD_TESTS AND NOT TARGET nv::svg_cxx_fixture))
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_CURRENT_BINARY_DIR}/nv_svg_cxx")
endif()

nv_define_desktop_component_module(
  TARGET nv_svg_windows ALIAS nv::svg_windows TOOLKIT WINDOWS
  SOURCES NvWinD2DSvg.cpp LIBS nv::svg_cxx WIN32_LIBS d2d1 windowscodecs ole32
)

if(NV_SVG_WINDOWS_BUILD_TESTS)
  enable_testing()

  add_executable(nv_svg_windows_test tests/test_svg_adaptive_card.cpp)
  set_target_properties(nv_svg_windows_test PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nv_svg_windows_test PRIVATE nv::svg_windows nv::svg_cxx_fixture)
  nv_set_desktop_warnings(nv_svg_windows_test)
  add_test(NAME nv_svg_windows COMMAND nv_svg_windows_test)

  # Standalone header self-containment checks.
  set(_hdr_tu "${CMAKE_CURRENT_BINARY_DIR}/header_check_svg_windows.cpp")
  file(WRITE "${_hdr_tu}" "#include <nv/svg/windows/detail/wic_png.hpp>\n#include <nv/svg/windows/adaptive_card.hpp>\n#include <nv/svg/windows/svg_paint_component.hpp>\n")
  add_library(nv_svg_windows_hdr_check OBJECT "${_hdr_tu}")
  set_target_properties(nv_svg_windows_hdr_check PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nv_svg_windows_hdr_check PRIVATE nv::svg_windows)
  nv_set_desktop_warnings(nv_svg_windows_hdr_check)
endif()
