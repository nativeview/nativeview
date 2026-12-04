cmake_minimum_required(VERSION 3.20)
project(nve_progress_cxx LANGUAGES C CXX)

# Header-only C++20 `nve.progress` leaf: generated table mirror, fraction evaluator, and `ProgressPaintState`.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")
nve_define_cxx_abi_target(NAME progress INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")
