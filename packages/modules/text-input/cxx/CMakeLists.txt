cmake_minimum_required(VERSION 3.21)
project(nve_text_input_cxx LANGUAGES C CXX)

# Header-only C/C++20 `nve.text_input` leaf: generated table & value-set mirrors
# (`nve_text_input_tables.generated.h`, `nve_text_input_values.generated.h`),
# `controlled_text.hpp`, and `text_input_hints.hpp`.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveModuleCxx.cmake")
nve_define_cxx_abi_target(NAME text_input INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")

if(PROJECT_IS_TOP_LEVEL)
  option(NVE_TEXT_INPUT_CXX_SANITIZERS "Enable ASan/UBSan on nve_text_input_cxx_test" OFF)
  set(CMAKE_CXX_STANDARD 20)
  set(CMAKE_CXX_STANDARD_REQUIRED ON)
  enable_testing()
  add_executable(nve_text_input_cxx_test
    tests/text_input_cxx_test.cpp
    tests/text_input_cxx_core_first_test.cpp
  )
  if(MSVC)
    target_compile_options(nve_text_input_cxx_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX)
  else()
    target_compile_options(nve_text_input_cxx_test PRIVATE -Wall -Wextra -Werror)
    if(NVE_TEXT_INPUT_CXX_SANITIZERS)
      target_compile_options(nve_text_input_cxx_test PRIVATE -fsanitize=address,undefined -fno-omit-frame-pointer)
      target_link_options(nve_text_input_cxx_test PRIVATE -fsanitize=address,undefined)
    endif()
  endif()
  target_link_libraries(nve_text_input_cxx_test PRIVATE nve::text_input_cxx)
  add_test(NAME text_input_cxx_test COMMAND nve_text_input_cxx_test)
endif()
