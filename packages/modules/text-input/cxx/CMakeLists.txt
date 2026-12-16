cmake_minimum_required(VERSION 3.21)
project(nv_text_input_cxx LANGUAGES C CXX)

# Header-only C/C++20 `nv.text_input` leaf: generated table & value-set mirrors
# (`nv_text_input_tables.generated.h`, `nv_text_input_values.generated.h`),
# `controlled.hpp`, and `nv/text_input/hints.hpp`.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")
nv_define_cxx_abi_target(NAME text_input INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")

if(PROJECT_IS_TOP_LEVEL)
  option(NV_TEXT_INPUT_CXX_SANITIZERS "Enable ASan/UBSan on nv_text_input_cxx_test" OFF)
  set(CMAKE_CXX_STANDARD 20)
  set(CMAKE_CXX_STANDARD_REQUIRED ON)
  enable_testing()
  add_executable(nv_text_input_cxx_test
    tests/behavior.cpp
    tests/conversation.cpp
    tests/core_first.cpp
    tests/spans.cpp
    tests/selection.cpp
  )
  if(MSVC)
    target_compile_options(nv_text_input_cxx_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX)
  else()
    target_compile_options(nv_text_input_cxx_test PRIVATE -Wall -Wextra -Werror)
    if(NV_TEXT_INPUT_CXX_SANITIZERS)
      target_compile_options(nv_text_input_cxx_test PRIVATE -fsanitize=address,undefined -fno-omit-frame-pointer)
      target_link_options(nv_text_input_cxx_test PRIVATE -fsanitize=address,undefined)
    endif()
  endif()
  target_link_libraries(nv_text_input_cxx_test PRIVATE nv::text_input_cxx)
  add_test(NAME text_input_cxx_test COMMAND nv_text_input_cxx_test)
endif()
