cmake_minimum_required(VERSION 3.24)
project(nv_image_gtk LANGUAGES C CXX)

if(NOT TARGET nv_image_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_gtk4()

  if(NOT TARGET nv::image_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_image_cxx")
  endif()
  include("${CMAKE_CURRENT_SOURCE_DIR}/../cxx/NvImageCacheCAbi.cmake")
  if(NOT TARGET nv::assets_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../assets/cxx" "${CMAKE_BINARY_DIR}/nv_assets_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_image_gtk ALIAS nv::image_gtk TOOLKIT GTK
    SOURCES Core.cpp Paintable.cpp Widget.cpp LIBS nv::image_cxx nv::image_cache_cabi nv::assets_cxx
  )
endif()
