cmake_minimum_required(VERSION 3.21)
project(nve_image_cxx LANGUAGES C CXX)

# Header-only C/C++20 `nve.image` leaf: generated table mirror (`nve_image_tables.generated.h`),
# `image_cache_abi.h` (inbound C ABI), `image_source.hpp` (`nve.res.image_src` codec), and
# `paint_state.hpp` (shared per-node snapshot state across GTK4, Qt, and Windows).
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")
if(NOT TARGET nve::media_fit_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../media-fit/cxx" "${CMAKE_BINARY_DIR}/nve_media_fit_cxx")
endif()
nve_define_cxx_abi_target(NAME image INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")
target_link_libraries(nve_image_cxx INTERFACE nve::media_fit_cxx)

if(PROJECT_IS_TOP_LEVEL)
  set(CMAKE_CXX_STANDARD 20)
  set(CMAKE_CXX_STANDARD_REQUIRED ON)
  enable_testing()
  add_executable(nve_image_cxx_test tests/image_cxx_test.cpp)
  if(MSVC)
    target_compile_options(nve_image_cxx_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX)
  else()
    target_compile_options(nve_image_cxx_test PRIVATE -Wall -Wextra -Werror)
  endif()
  target_link_libraries(nve_image_cxx_test PRIVATE nve::image_cxx)
  add_test(NAME image_cxx_test COMMAND nve_image_cxx_test)

  add_executable(nve_image_c11_abi_test tests/image_c11_abi_test.c)
  set_target_properties(nve_image_c11_abi_test PROPERTIES
    C_STANDARD 11
    C_STANDARD_REQUIRED ON
    C_EXTENSIONS OFF)
  if(MSVC)
    target_compile_options(nve_image_c11_abi_test PRIVATE /W4 /WX)
  else()
    target_compile_options(nve_image_c11_abi_test PRIVATE -Wall -Wextra -Werror -Wpedantic)
  endif()
  target_link_libraries(nve_image_c11_abi_test PRIVATE nve::image_cxx)
  add_test(NAME image_c11_abi_test COMMAND nve_image_c11_abi_test)
endif()
