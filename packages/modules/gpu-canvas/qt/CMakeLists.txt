cmake_minimum_required(VERSION 3.24)
project(nv_gpu_canvas_qt LANGUAGES C CXX)

if(NOT TARGET nv_gpu_canvas_qt)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_qt6()

  if(NOT TARGET nv::gpu_canvas_host)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/.." "${CMAKE_BINARY_DIR}/nv_gpu_canvas_core")
  endif()
  if(NOT TARGET nv::media_fit_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../media-fit/cxx" "${CMAKE_BINARY_DIR}/nv_media_fit_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_gpu_canvas_qt ALIAS nv::gpu_canvas_qt TOOLKIT QT
    SOURCES Component.cpp LIBS nv::gpu_canvas_host nv::media_fit_cxx Qt6::Widgets
  )
  set_target_properties(nv_gpu_canvas_qt PROPERTIES AUTOMOC OFF)
endif()
