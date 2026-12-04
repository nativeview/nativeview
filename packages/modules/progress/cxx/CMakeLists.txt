cmake_minimum_required(VERSION 3.20)
project(nv_progress_cxx LANGUAGES C CXX)

# Header-only C++20 `nv.progress` leaf: generated table mirror, fraction evaluator, and `ProgressPaintState`.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")
nv_define_cxx_abi_target(NAME progress INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")
