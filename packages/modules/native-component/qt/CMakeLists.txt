cmake_minimum_required(VERSION 3.24)
project(nv_native_component_qt LANGUAGES C CXX)

# Qt 6 `nv.native_component` leaf: app-registered `QWidget` / `QQuickItem` factories + placeholders.
if(NOT TARGET nv_native_component_qt)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_qt6()

  if(NOT TARGET nv::native_component_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_native_component_cxx")
  endif()

  set(_libs nv::native_component_cxx Qt6::Widgets)
  if(TARGET Qt6::Quick)
    list(APPEND _libs Qt6::Quick)
  endif()
  nv_define_desktop_component_module(
    TARGET nv_native_component_qt ALIAS nv::native_component_qt TOOLKIT QT
    SOURCES NvQtNativeComponent.cpp LIBS ${_libs}
  )
  if(TARGET Qt6::Quick)
    target_compile_definitions(nv_native_component_qt PUBLIC NV_QT_HAS_QUICK=1)
  endif()
endif()
