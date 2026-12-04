cmake_minimum_required(VERSION 3.20)
project(nve_media_fit_cxx LANGUAGES C CXX)

# Header-only C/C++20 `nve-media-fit` leaf: generated `ImageFit` / `ImageSampling` value sets
# (`nve_media_fit_values.generated.h`) plus shared aspect-preserving placement math.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")
nve_define_cxx_abi_target(NAME media_fit INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")
