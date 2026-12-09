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

  option(NV_GPU_CANVAS_WINDOWS_BUILD_TESTS "Build nv_gpu_canvas_windows unit tests" ${PROJECT_IS_TOP_LEVEL})
  if(NV_GPU_CANVAS_WINDOWS_BUILD_TESTS)
    enable_testing()
    add_executable(nv_gpu_canvas_windows_test tests/component.cpp)
    set_target_properties(nv_gpu_canvas_windows_test PROPERTIES
      CXX_STANDARD 20
      CXX_STANDARD_REQUIRED ON
      CXX_EXTENSIONS OFF
    )
    target_link_libraries(nv_gpu_canvas_windows_test PRIVATE nv::gpu_canvas_windows)
    if(WIN32)
      target_link_libraries(nv_gpu_canvas_windows_test PRIVATE windowscodecs ole32)
    endif()
    nv_set_desktop_warnings(nv_gpu_canvas_windows_test)
    add_test(NAME nv_gpu_canvas_windows COMMAND nv_gpu_canvas_windows_test)
  endif()
endif()
