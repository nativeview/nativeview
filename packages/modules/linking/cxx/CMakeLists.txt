cmake_minimum_required(VERSION 3.21)
project(nve_linking_cxx LANGUAGES C CXX)

# Header-only C/C++20 `nve.link` leaf: generated table mirror (`nve_linking_tables.generated.h`),
# deep-link policy header (`nve_deep_link_policy.generated.h`), and URL validation / queue helpers.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")
nve_define_cxx_abi_target(NAME linking INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")
