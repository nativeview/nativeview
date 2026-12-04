cmake_minimum_required(VERSION 3.21)
project(nv_linking_cxx LANGUAGES C CXX)

# Header-only C/C++20 `nv.link` leaf: generated table mirror (`nv_linking_tables.generated.h`),
# deep-link policy header (`nv_deep_link_policy.generated.h`), and URL validation / queue helpers.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")
nv_define_cxx_abi_target(NAME linking INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")
