cmake_minimum_required(VERSION 3.21)
project(nv_date_picker_cxx LANGUAGES C CXX)

# Header-only C/C++20 `nv.date_picker` leaf: generated table and policy mirrors
# (`nv_date_picker_tables.generated.h`, `nv_date_picker_policy.generated.h`) plus
# `nv/date_picker/state.hpp`.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")
nv_define_cxx_abi_target(NAME date_picker INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")

if(PROJECT_IS_TOP_LEVEL)
  option(NV_DATE_PICKER_CXX_SANITIZERS "Enable ASan/UBSan on nv_date_picker_cxx_test" OFF)
  set(CMAKE_CXX_STANDARD 20)
  set(CMAKE_CXX_STANDARD_REQUIRED ON)
  enable_testing()
  add_executable(nv_date_picker_cxx_test tests/behavior.cpp)
  if(MSVC)
    target_compile_options(nv_date_picker_cxx_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX)
  else()
    target_compile_options(nv_date_picker_cxx_test PRIVATE -Wall -Wextra -Werror)
    if(NV_DATE_PICKER_CXX_SANITIZERS)
      target_compile_options(nv_date_picker_cxx_test PRIVATE -fsanitize=address,undefined -fno-omit-frame-pointer)
      target_link_options(nv_date_picker_cxx_test PRIVATE -fsanitize=address,undefined)
    endif()
  endif()
  target_link_libraries(nv_date_picker_cxx_test PRIVATE nv::date_picker_cxx)
  add_test(NAME date_picker_cxx_test COMMAND nv_date_picker_cxx_test)
endif()
