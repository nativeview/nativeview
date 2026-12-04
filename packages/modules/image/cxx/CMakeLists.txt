cmake_minimum_required(VERSION 3.20)
project(nve_image_cxx LANGUAGES C CXX)

# Header-only C/C++20 `nve.image` leaf: generated table mirror (`nve_image_tables.generated.h`),
# `image_cache_abi.h` (inbound C ABI), and `image_source.hpp` (`nve.res.image_src` codec).
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")
nve_define_cxx_abi_target(NAME image INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")
if(TARGET nve::media_fit_cxx)
  target_link_libraries(nve_image_cxx INTERFACE nve::media_fit_cxx)
else()
  target_include_directories(nve_image_cxx INTERFACE
    "${CMAKE_CURRENT_SOURCE_DIR}/../../media-fit/cxx/include")
endif()
