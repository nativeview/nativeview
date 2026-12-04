cmake_minimum_required(VERSION 3.20)
project(nve_image_windows LANGUAGES C CXX)

# C++20 `nve.image` Windows leaf: portable `ImagePaintState` snapshot preparation + Direct2D/WIC
# `WinPaintComponent` plugin (`NveWinD2DImage.cpp`).
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
nve_ensure_abi_codegen()

if(NOT TARGET nve::image_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nve_image_cxx")
endif()
include("${CMAKE_CURRENT_SOURCE_DIR}/../cxx/NveImageCacheCAbi.cmake")

nve_define_desktop_component_module(
  TARGET nve_image_windows ALIAS nve::image_windows TOOLKIT WINDOWS
  SOURCES NveWinD2DImage.cpp LIBS nve::image_cxx nve::image_cache_cabi
  WIN32_LIBS d2d1 windowscodecs ole32 shlwapi crypt32
)
