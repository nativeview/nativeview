cmake_minimum_required(VERSION 3.21)
project(nv_native_component_cxx LANGUAGES C CXX)

# Header-only C++20 `nv.native_component` leaf: generated table + policy mirrors and the
# toolkit-generic factory registry / `NativeViewComponent` (`native_component.hpp`).
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")
nv_define_cxx_abi_target(NAME native_component INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")

if(PROJECT_IS_TOP_LEVEL)
  set(CMAKE_CXX_STANDARD 20)
  set(CMAKE_CXX_STANDARD_REQUIRED ON)
  enable_testing()
  add_executable(nv_native_component_cxx_test tests/native_component_cxx_test.cpp)
  if(MSVC)
    target_compile_options(nv_native_component_cxx_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX)
  else()
    target_compile_options(nv_native_component_cxx_test PRIVATE -Wall -Wextra -Werror -fsanitize=address,undefined)
    target_link_options(nv_native_component_cxx_test PRIVATE -fsanitize=address,undefined)
  endif()
  target_link_libraries(nv_native_component_cxx_test PRIVATE nv::native_component_cxx)
  add_test(NAME native_component_cxx_test COMMAND nv_native_component_cxx_test)
endif()
