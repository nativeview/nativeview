cmake_minimum_required(VERSION 3.20)
project(nve_toggle_cxx LANGUAGES C CXX)

# Header-only C++20 `nve.toggle` leaf: generated table mirror, geometry, and `TogglePaintState`.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")
nve_define_cxx_abi_target(NAME toggle INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")
