cmake_minimum_required(VERSION 3.20)
project(nve_charts_cxx LANGUAGES C CXX)

# Header-only C++20 `nve.chart` leaf for native C++ hosts: generated table mirror,
# generated `nve.res.chart_spec` flat-op decoder, `ChartPalette`, and `ChartTable`.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")
nve_define_cxx_abi_target(NAME charts INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")

option(NVE_CHARTS_CXX_BUILD_TESTS "Build the nve_charts_cxx test suite" ${PROJECT_IS_TOP_LEVEL})
if(NVE_CHARTS_CXX_BUILD_TESTS)
  enable_testing()
  add_executable(nve_chart_spec_decode_test tests/test_chart_spec_decode.cpp)
  set_target_properties(nve_chart_spec_decode_test PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nve_chart_spec_decode_test PRIVATE nve_charts_cxx)
  if(MSVC)
    target_compile_options(nve_chart_spec_decode_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX /DNOMINMAX /DWIN32_LEAN_AND_MEAN)
  else()
    target_compile_options(nve_chart_spec_decode_test PRIVATE -Wall -Wextra -Werror -pedantic -Wconversion -Wshadow)
  endif()
  add_test(NAME nve_chart_spec_decode COMMAND nve_chart_spec_decode_test)
endif()
