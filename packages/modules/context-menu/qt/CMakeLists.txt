cmake_minimum_required(VERSION 3.24)
project(nv_context_menu_qt LANGUAGES C CXX)

if(NOT TARGET nv_context_menu_qt)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_qt6()

  if(NOT TARGET nv::context_menu_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_context_menu_cxx")
  endif()

  set(_sources Widget.cpp)
  set(_libs nv::context_menu_cxx Qt6::Widgets)
  if(TARGET Qt6::Quick)
    list(APPEND _sources Quick.cpp)
    list(APPEND _libs Qt6::Quick)
  endif()

  nv_define_desktop_component_module(
    TARGET nv_context_menu_qt ALIAS nv::context_menu_qt TOOLKIT QT
    SOURCES ${_sources} LIBS ${_libs}
  )
  if(TARGET Qt6::Quick)
    target_compile_definitions(nv_context_menu_qt PUBLIC NV_QT_HAS_QUICK=1)
  endif()
endif()
