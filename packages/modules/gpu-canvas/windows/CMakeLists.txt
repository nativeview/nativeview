cmake_minimum_required(VERSION 3.24)
project(nv_gpu_canvas_windows LANGUAGES C CXX)

if(NOT TARGET nv_gpu_canvas_windows)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvCodegen.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_ensure_abi_codegen()

  if(NOT TARGET nv::gpu_canvas_host)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/.." "${CMAKE_BINARY_DIR}/nv_gpu_canvas_core")
  endif()
  if(NOT TARGET nv::media_fit_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../media-fit/cxx" "${CMAKE_BINARY_DIR}/nv_media_fit_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_gpu_canvas_windows ALIAS nv::gpu_canvas_windows TOOLKIT WINDOWS
    SOURCES Component.cpp LIBS nv::gpu_canvas_host nv::media_fit_cxx
    WIN32_LIBS d2d1 d3d11 dxgi ole32 kernel32
  )
endif()
