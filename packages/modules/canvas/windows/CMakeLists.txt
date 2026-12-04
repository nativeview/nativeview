cmake_minimum_required(VERSION 3.24)
project(nve_canvas_windows LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
nve_ensure_abi_codegen()

if(NOT TARGET nve::canvas_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_CURRENT_BINARY_DIR}/nve_canvas_cxx")
endif()

if(NOT TARGET nve_canvas_windows)
  add_library(nve_canvas_windows STATIC NveWinD2DCanvas.cpp)
  add_library(nve::canvas_windows ALIAS nve_canvas_windows)
  set_target_properties(nve_canvas_windows PROPERTIES
    CXX_STANDARD 20
    CXX_STANDARD_REQUIRED ON
    CXX_EXTENSIONS OFF
  )
  target_include_directories(nve_canvas_windows PUBLIC
    "${CMAKE_CURRENT_SOURCE_DIR}/include"
    "${CMAKE_CURRENT_SOURCE_DIR}/../../../backends/windows"
    "${CMAKE_CURRENT_SOURCE_DIR}/../../../../packages/core/host-cxx/include"
  )
  target_link_libraries(nve_canvas_windows PUBLIC nve::canvas_cxx)
  if(WIN32)
    target_compile_definitions(nve_canvas_windows PRIVATE NOMINMAX WIN32_LEAN_AND_MEAN UNICODE _UNICODE)
    target_link_libraries(nve_canvas_windows PUBLIC d2d1)
  endif()
  nve_set_desktop_warnings(nve_canvas_windows)
endif()
