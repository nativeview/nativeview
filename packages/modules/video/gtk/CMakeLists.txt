cmake_minimum_required(VERSION 3.24)
project(nv_video_gtk LANGUAGES C CXX)

if(NOT TARGET nv_video_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_gtk4()

  if(NOT TARGET nv::video_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_video_cxx")
  endif()

  pkg_check_modules(NV_GSTREAMER QUIET IMPORTED_TARGET gstreamer-1.0 gstreamer-video-1.0)

  nv_define_desktop_component_module(
    TARGET nv_video_gtk ALIAS nv::video_gtk TOOLKIT GTK
    SOURCES Host.cpp Component.cpp LIBS nv::video_cxx
  )
  if(TARGET PkgConfig::NV_GSTREAMER)
    target_compile_definitions(nv_video_gtk PUBLIC NV_HAS_GSTREAMER=1)
    target_link_libraries(nv_video_gtk PRIVATE PkgConfig::NV_GSTREAMER)
  else()
    target_compile_definitions(nv_video_gtk PUBLIC NV_HAS_GSTREAMER=0)
  endif()
endif()
