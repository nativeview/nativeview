cmake_minimum_required(VERSION 3.24)
project(nv_gpu_canvas_cxx LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")

if(NOT TARGET nv::media_fit_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../media-fit/cxx" "${CMAKE_BINARY_DIR}/nv_media_fit_cxx")
endif()

nv_define_cxx_abi_target(NAME gpu_canvas INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")
target_link_libraries(nv_gpu_canvas_cxx INTERFACE nv::media_fit_cxx)

if(NOT TARGET nv_gpu_canvas_host)
  nv_module_warnings(_nv_gpu_canvas_warnings)
  if(PROJECT_IS_TOP_LEVEL)
    add_library(nv_gpu_canvas_host STATIC owned_frame.cpp frame_store.cpp host.cpp)
  else()
    add_library(nv_gpu_canvas_host STATIC EXCLUDE_FROM_ALL owned_frame.cpp frame_store.cpp host.cpp)
  endif()
  add_library(nv::gpu_canvas_host ALIAS nv_gpu_canvas_host)
  set_target_properties(nv_gpu_canvas_host PROPERTIES
    CXX_STANDARD 20
    CXX_STANDARD_REQUIRED ON
    AUTOMOC OFF
  )
  target_compile_options(nv_gpu_canvas_host PRIVATE ${_nv_gpu_canvas_warnings})
  target_link_libraries(nv_gpu_canvas_host PUBLIC nv::gpu_canvas_cxx)
  if(APPLE)
    target_link_libraries(nv_gpu_canvas_host PUBLIC "-framework CoreFoundation" "-framework IOSurface")
  elseif(WIN32)
    target_link_libraries(nv_gpu_canvas_host PUBLIC kernel32)
  elseif(ANDROID)
    target_link_libraries(nv_gpu_canvas_host PRIVATE dl)
  elseif(UNIX)
    target_link_libraries(nv_gpu_canvas_host PRIVATE pthread)
  endif()
endif()

if(PROJECT_IS_TOP_LEVEL)
  set(CMAKE_CXX_STANDARD 20)
  set(CMAKE_CXX_STANDARD_REQUIRED ON)
  enable_testing()

  nv_module_warnings(_nv_gpu_canvas_test_warnings)
  add_executable(nv_gpu_canvas_frame_store_test tests/frame_store.cpp)
  target_compile_options(nv_gpu_canvas_frame_store_test PRIVATE ${_nv_gpu_canvas_test_warnings})
  target_link_libraries(nv_gpu_canvas_frame_store_test PRIVATE nv::gpu_canvas_host)
  add_test(NAME gpu_canvas_frame_store_test COMMAND nv_gpu_canvas_frame_store_test)
endif()
