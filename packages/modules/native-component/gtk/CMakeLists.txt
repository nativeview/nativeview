cmake_minimum_required(VERSION 3.24)
project(nv_native_component_gtk LANGUAGES C CXX)

# GTK4 `nv.native_component` leaf: app-registered `GtkWidget` factories + placeholder label.
if(NOT TARGET nv_native_component_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_gtk4()

  if(NOT TARGET nv::native_component_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_native_component_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_native_component_gtk ALIAS nv::native_component_gtk TOOLKIT GTK
    SOURCES NvGtkNativeComponent.cpp LIBS nv::native_component_cxx
  )
endif()
