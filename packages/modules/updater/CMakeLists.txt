cmake_minimum_required(VERSION 3.24)
project(nativeview_updater LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

if(NOT TARGET nv::host_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../core/host-cxx" "${CMAKE_CURRENT_BINARY_DIR}/nv_host_cxx")
endif()

nv_define_cxx_abi_target(NAME updater)
