cmake_minimum_required(VERSION 3.21)
project(nve_adaptive_paint_cxx LANGUAGES C CXX)

# Header-only C/C++20 `nve.adaptive_paint` leaf: generated table mirror
# (`nve_adaptive_paint_tables.generated.h`) with `SystemColor` and `SemanticTone` constants.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")
nve_define_cxx_abi_target(NAME adaptive_paint INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")
