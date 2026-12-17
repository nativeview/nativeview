cmake_minimum_required(VERSION 3.21)
project(nv_media_fit_cxx LANGUAGES C CXX)

# Header-only C/C++20 `nativeview-media-fit` leaf: generated `ImageFit` / `ImageSampling` value sets
# (`nv_media_fit_values.generated.h`) plus shared aspect-preserving placement math.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")
nv_define_cxx_abi_target(NAME media_fit INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")

if(PROJECT_IS_TOP_LEVEL)
  set(CMAKE_CXX_STANDARD 20)
  set(CMAKE_CXX_STANDARD_REQUIRED ON)
  enable_testing()
  add_executable(nv_media_fit_cxx_test tests/behavior.cpp)
  if(MSVC)
    target_compile_options(nv_media_fit_cxx_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX)
  else()
    target_compile_options(nv_media_fit_cxx_test PRIVATE -Wall -Wextra -Werror)
  endif()
  target_link_libraries(nv_media_fit_cxx_test PRIVATE nv::media_fit_cxx)
  target_compile_definitions(nv_media_fit_cxx_test PRIVATE
    NV_MEDIA_FIT_FRAMING_FIXTURE="${CMAKE_CURRENT_SOURCE_DIR}/../tests/golden/framing.txt")
  add_test(NAME media_fit_cxx_test COMMAND nv_media_fit_cxx_test)
endif()
