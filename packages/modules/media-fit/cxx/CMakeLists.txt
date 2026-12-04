cmake_minimum_required(VERSION 3.21)
project(nve_media_fit_cxx LANGUAGES C CXX)

# Header-only C/C++20 `nve-media-fit` leaf: generated `ImageFit` / `ImageSampling` value sets
# (`nve_media_fit_values.generated.h`) plus shared aspect-preserving placement math.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")
nve_define_cxx_abi_target(NAME media_fit INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")

if(PROJECT_IS_TOP_LEVEL)
  set(CMAKE_CXX_STANDARD 20)
  set(CMAKE_CXX_STANDARD_REQUIRED ON)
  enable_testing()
  add_executable(nve_media_fit_cxx_test tests/media_fit_cxx_test.cpp)
  if(MSVC)
    target_compile_options(nve_media_fit_cxx_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX)
  else()
    target_compile_options(nve_media_fit_cxx_test PRIVATE -Wall -Wextra -Werror)
  endif()
  target_link_libraries(nve_media_fit_cxx_test PRIVATE nve::media_fit_cxx)
  add_test(NAME media_fit_cxx_test COMMAND nve_media_fit_cxx_test)
endif()
