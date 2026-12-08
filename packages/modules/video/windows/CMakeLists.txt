cmake_minimum_required(VERSION 3.24)
project(nv_video_windows LANGUAGES C CXX)

if(NOT TARGET nv_video_windows)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvCodegen.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_ensure_abi_codegen()

  if(NOT TARGET nv::video_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_video_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_video_windows ALIAS nv::video_windows TOOLKIT WINDOWS
    SOURCES Host.cpp Callbacks.cpp Component.cpp LIBS nv::video_cxx
    WIN32_LIBS ole32 user32 kernel32
  )
endif()
