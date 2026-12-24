cmake_minimum_required(VERSION 3.20)
project(nv_particles_cxx LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")
nv_define_cxx_abi_target(NAME particles INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")

if(PROJECT_IS_TOP_LEVEL)
  enable_testing()
  nv_add_module_test(nv_particles_player_test SOURCES tests/player_test.cpp LIBS nv::particles_cxx)
endif()
