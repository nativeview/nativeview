cmake_minimum_required(VERSION 3.20)
project(nv_image_windows LANGUAGES C CXX)

# C++20 `nv.image` Windows leaf: portable `ImagePaintState` snapshot preparation + Direct2D/WIC
# `WinPaintComponent` plugin (`NvWinD2DImage.cpp`).
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_ensure_abi_codegen()

if(NOT TARGET nv::image_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_image_cxx")
endif()
include("${CMAKE_CURRENT_SOURCE_DIR}/../cxx/NvImageCacheCAbi.cmake")
if(NOT TARGET nv::assets_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../assets/cxx" "${CMAKE_BINARY_DIR}/nv_assets_cxx")
endif()

nv_define_desktop_component_module(
  TARGET nv_image_windows ALIAS nv::image_windows TOOLKIT WINDOWS
  SOURCES NvWinD2DImage.cpp LIBS nv::image_cxx nv::image_cache_cabi nv::assets_cxx
  WIN32_LIBS d2d1 windowscodecs ole32 shlwapi crypt32
)
