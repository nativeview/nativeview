cmake_minimum_required(VERSION 3.20)
project(nve_svg_windows LANGUAGES C CXX)

# C++20 `nve.svg` Windows leaf: Direct2D `WinPaintComponent` plugin (`NveWinD2DSvg.cpp`) plus the
# header-only Adaptive Cards 1.5 helper (reusing `nve::svg_cxx`, zero `nve::runtime` dependency).
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
nve_ensure_abi_codegen()

option(NVE_SVG_WINDOWS_BUILD_TESTS "Build the nve_svg_windows test suite" ${PROJECT_IS_TOP_LEVEL})

if(NOT TARGET nve::svg_cxx OR (NVE_SVG_WINDOWS_BUILD_TESTS AND NOT TARGET nve::svg_cxx_fixture))
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_CURRENT_BINARY_DIR}/nve_svg_cxx")
endif()

nve_define_desktop_component_module(
  TARGET nve_svg_windows ALIAS nve::svg_windows TOOLKIT WINDOWS
  SOURCES NveWinD2DSvg.cpp LIBS nve::svg_cxx WIN32_LIBS d2d1 windowscodecs ole32
)

if(NVE_SVG_WINDOWS_BUILD_TESTS)
  enable_testing()

  add_executable(nve_svg_windows_test tests/test_svg_adaptive_card.cpp)
  set_target_properties(nve_svg_windows_test PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nve_svg_windows_test PRIVATE nve::svg_windows nve::svg_cxx_fixture)
  nve_set_desktop_warnings(nve_svg_windows_test)
  add_test(NAME nve_svg_windows COMMAND nve_svg_windows_test)

  # Standalone header self-containment checks.
  set(_hdr_tu "${CMAKE_CURRENT_BINARY_DIR}/header_check_svg_windows.cpp")
  file(WRITE "${_hdr_tu}" "#include <nve/svg/windows/detail/wic_png.hpp>\n#include <nve/svg/windows/adaptive_card.hpp>\n#include <nve/svg/windows/svg_paint_component.hpp>\n")
  add_library(nve_svg_windows_hdr_check OBJECT "${_hdr_tu}")
  set_target_properties(nve_svg_windows_hdr_check PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nve_svg_windows_hdr_check PRIVATE nve::svg_windows)
  nve_set_desktop_warnings(nve_svg_windows_hdr_check)
endif()
