cmake_minimum_required(VERSION 3.20)
project(nv_particles_cxx LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")
nv_define_cxx_abi_target(NAME particles INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")
