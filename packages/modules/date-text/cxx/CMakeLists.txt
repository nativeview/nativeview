cmake_minimum_required(VERSION 3.20)
project(nve_date_text_cxx LANGUAGES C CXX)

# Header-only C++20 `nve.date_text` leaf: generated table mirror, formatter, and `DateTextPaintState`.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")
nve_define_cxx_abi_target(NAME date_text INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")
