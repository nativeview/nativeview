cmake_minimum_required(VERSION 3.20)
project(nve_gauge_cxx LANGUAGES C CXX)

# Header-only C++20 `nve.gauge` leaf: generated table mirror, fraction normalizer, and `GaugePaintState`.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")
nve_define_cxx_abi_target(NAME gauge INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")
