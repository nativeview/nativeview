cmake_minimum_required(VERSION 3.20)
project(nv_gauge_cxx LANGUAGES C CXX)

# Header-only C++20 `nv.gauge` leaf: generated table mirror, fraction normalizer, and `GaugePaintState`.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")
nv_define_cxx_abi_target(NAME gauge INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")
