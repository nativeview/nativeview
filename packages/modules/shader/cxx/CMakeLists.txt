cmake_minimum_required(VERSION 3.20)
project(nv_shader_cxx LANGUAGES C CXX)

# Header-only C++20 `nv.shader` leaf for native C++ hosts: generated table mirror,
# zero-copy `nv.res.shader_uniforms` / `nv.res.shader_source` decoders, deterministic
# CPU preset evaluator, and shared bounded LRU surface cache / paint state.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")
nv_define_cxx_abi_target(NAME shader INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")

option(NV_SHADER_CXX_BUILD_TESTS "Build the nv_shader_cxx test suite" ${PROJECT_IS_TOP_LEVEL})
option(NV_SHADER_CXX_SANITIZERS "Enable ASan + UBSan on nv_shader_cxx tests" ON)
if(NV_SHADER_CXX_BUILD_TESTS)
  enable_testing()
  add_executable(nv_shader_core_test tests/core.cpp)
  set_target_properties(nv_shader_core_test PROPERTIES
    CXX_STANDARD 20
    CXX_STANDARD_REQUIRED ON
    CXX_EXTENSIONS OFF
  )
  target_link_libraries(nv_shader_core_test PRIVATE nv_shader_cxx)
  if(MSVC)
    target_compile_options(nv_shader_core_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX /DNOMINMAX /DWIN32_LEAN_AND_MEAN)
  else()
    target_compile_options(nv_shader_core_test PRIVATE -Wall -Wextra -Werror -pedantic -Wconversion -Wshadow)
    if(NV_SHADER_CXX_SANITIZERS AND NOT WIN32)
      target_compile_options(nv_shader_core_test PRIVATE -fsanitize=address,undefined -fno-omit-frame-pointer)
      target_link_options(nv_shader_core_test PRIVATE -fsanitize=address,undefined)
    endif()
  endif()
  add_test(NAME nv_shader_core COMMAND nv_shader_core_test)
endif()
