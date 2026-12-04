cmake_minimum_required(VERSION 3.20)
project(nv_toggle_cxx LANGUAGES C CXX)

# Header-only C++20 `nv.toggle` leaf: generated table mirror, geometry, and `TogglePaintState`.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")
nv_define_cxx_abi_target(NAME toggle INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")
