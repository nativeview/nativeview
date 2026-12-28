cmake_minimum_required(VERSION 3.24)
project(nv_webview_qt LANGUAGES C CXX)

if(NOT TARGET nv_webview_qt)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_qt6()

  if(NOT TARGET nv::webview_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_webview_cxx")
  endif()

  find_package(Qt6 6.4 COMPONENTS WebEngineWidgets WebChannel Network QUIET)

  set(_sources Host.cpp Component.cpp)
  set(_libs nv::webview_cxx Qt6::Widgets)
  if(TARGET Qt6::WebEngineWidgets AND TARGET Qt6::WebChannel)
    list(APPEND _sources Bridge.hpp)
  endif()

  nv_define_desktop_component_module(
    TARGET nv_webview_qt ALIAS nv::webview_qt TOOLKIT QT
    SOURCES ${_sources} LIBS ${_libs}
  )
  if(TARGET Qt6::WebEngineWidgets AND TARGET Qt6::WebChannel)
    set_target_properties(nv_webview_qt PROPERTIES AUTOMOC ON)
    target_compile_definitions(nv_webview_qt PUBLIC NV_HAS_QT_WEBENGINE=1)
    target_link_libraries(nv_webview_qt PRIVATE Qt6::WebEngineWidgets Qt6::WebChannel Qt6::Network)
  else()
    set_target_properties(nv_webview_qt PROPERTIES AUTOMOC OFF)
    target_compile_definitions(nv_webview_qt PUBLIC NV_HAS_QT_WEBENGINE=0)
  endif()
endif()
