cmake_minimum_required(VERSION 3.24)
project(nv_webview_gtk LANGUAGES C CXX)

if(NOT TARGET nv_webview_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_gtk4()

  if(NOT TARGET nv::webview_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_webview_cxx")
  endif()

  pkg_check_modules(NV_WEBKITGTK QUIET IMPORTED_TARGET webkitgtk-6.0)

  nv_define_desktop_component_module(
    TARGET nv_webview_gtk ALIAS nv::webview_gtk TOOLKIT GTK
    SOURCES Host.cpp Component.cpp LIBS nv::webview_cxx
  )
  if(TARGET PkgConfig::NV_WEBKITGTK)
    target_compile_definitions(nv_webview_gtk PUBLIC NV_HAS_WEBKITGTK=1)
    target_link_libraries(nv_webview_gtk PRIVATE PkgConfig::NV_WEBKITGTK)
  else()
    target_compile_definitions(nv_webview_gtk PUBLIC NV_HAS_WEBKITGTK=0)
  endif()
endif()
