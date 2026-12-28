cmake_minimum_required(VERSION 3.24)
project(nativeview_fonts LANGUAGES C CXX)
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

if(APPLE AND CMAKE_GENERATOR MATCHES "Ninja|Xcode")
  enable_language(Swift)
endif()
nv_prepare_swift_provider(fonts Fonts [=[AppleFontsHost()]=])

nv_define_os_module(
  NAME fonts
  WIN_SOURCES windows/Host.cpp
  WIN_LIBS gdi32 dwrite ole32 uuid
  LINUX_SOURCES linux/Host.cpp
)
if(UNIX AND NOT APPLE AND TARGET nv_fonts_linux)
  target_link_libraries(nv_fonts_linux PRIVATE ${CMAKE_DL_LIBS})
endif()
