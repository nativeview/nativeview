cmake_minimum_required(VERSION 3.20)
project(nv_canvas_cxx LANGUAGES C CXX)

# Header-only C++20 `nv.canvas` leaf for native C++ hosts: generated table mirror,
# flat `u32`-word draw-list decoder / encoder, and the `CanvasTable` scene binding.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")
nv_define_cxx_abi_target(NAME canvas INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")

option(NV_CANVAS_CXX_BUILD_TESTS "Build the nv_canvas_cxx test suite" ${PROJECT_IS_TOP_LEVEL})
if(NV_CANVAS_CXX_BUILD_TESTS)
  enable_testing()
  # `draw_list`: the `nv::canvas` facade and encoder; `draw_list_codec`: the generated decoder.
  foreach(_suite draw_list draw_list_codec)
    add_executable(nv_canvas_${_suite}_test tests/${_suite}.cpp)
    set_target_properties(nv_canvas_${_suite}_test PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
    target_link_libraries(nv_canvas_${_suite}_test PRIVATE nv_canvas_cxx)
    if(MSVC)
      target_compile_options(nv_canvas_${_suite}_test PRIVATE /W4 /WX /utf-8 /Zc:__cplusplus /permissive- /DNOMINMAX /DWIN32_LEAN_AND_MEAN)
    else()
      target_compile_options(nv_canvas_${_suite}_test PRIVATE -Wall -Wextra -Werror -pedantic -Wconversion -Wshadow)
    endif()
    add_test(NAME nv_canvas_${_suite} COMMAND nv_canvas_${_suite}_test)
  endforeach()
endif()
