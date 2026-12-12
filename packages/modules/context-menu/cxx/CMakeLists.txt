cmake_minimum_required(VERSION 3.21)
project(nv_context_menu_cxx LANGUAGES C CXX)

# Header-only C/C++20 `nv.context_menu` leaf: generated table and policy mirrors
# (`nv_context_menu_tables.generated.h`, `nv_context_menu_policy.generated.h`) plus
# `nv/context_menu/state.hpp`.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")
nv_define_cxx_abi_target(NAME context_menu INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")

if(PROJECT_IS_TOP_LEVEL)
  option(NV_CONTEXT_MENU_CXX_SANITIZERS "Enable ASan/UBSan on nv_context_menu_cxx_test" OFF)
  set(CMAKE_CXX_STANDARD 20)
  set(CMAKE_CXX_STANDARD_REQUIRED ON)
  enable_testing()
  add_executable(nv_context_menu_cxx_test tests/behavior.cpp)
  if(MSVC)
    target_compile_options(nv_context_menu_cxx_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX)
  else()
    target_compile_options(nv_context_menu_cxx_test PRIVATE -Wall -Wextra -Werror)
    if(NV_CONTEXT_MENU_CXX_SANITIZERS)
      target_compile_options(nv_context_menu_cxx_test PRIVATE -fsanitize=address,undefined -fno-omit-frame-pointer)
      target_link_options(nv_context_menu_cxx_test PRIVATE -fsanitize=address,undefined)
    endif()
  endif()
  target_link_libraries(nv_context_menu_cxx_test PRIVATE nv::context_menu_cxx)
  add_test(NAME context_menu_cxx_test COMMAND nv_context_menu_cxx_test)
endif()
