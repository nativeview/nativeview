cmake_minimum_required(VERSION 3.21)
project(nv_segmented_control_cxx LANGUAGES C CXX)

# Header-only C/C++20 `nv.segmented_control` leaf: generated table and policy mirrors
# (`nv_segmented_control_tables.generated.h`, `nv_segmented_control_policy.generated.h`) plus
# `nv/segmented_control/state.hpp`.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")
nv_define_cxx_abi_target(NAME segmented_control INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")

if(PROJECT_IS_TOP_LEVEL)
  option(NV_SEGMENTED_CONTROL_CXX_SANITIZERS "Enable ASan/UBSan on nv_segmented_control_cxx_test" OFF)
  set(CMAKE_CXX_STANDARD 20)
  set(CMAKE_CXX_STANDARD_REQUIRED ON)
  enable_testing()
  add_executable(nv_segmented_control_cxx_test tests/behavior.cpp)
  if(MSVC)
    target_compile_options(nv_segmented_control_cxx_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX)
  else()
    target_compile_options(nv_segmented_control_cxx_test PRIVATE -Wall -Wextra -Werror -pedantic)
    if(NV_SEGMENTED_CONTROL_CXX_SANITIZERS)
      target_compile_options(nv_segmented_control_cxx_test PRIVATE -fsanitize=address,undefined -fno-omit-frame-pointer)
      target_link_options(nv_segmented_control_cxx_test PRIVATE -fsanitize=address,undefined)
    endif()
  endif()
  target_link_libraries(nv_segmented_control_cxx_test PRIVATE nv::segmented_control_cxx)
  add_test(NAME segmented_control_cxx_test COMMAND nv_segmented_control_cxx_test)
endif()
