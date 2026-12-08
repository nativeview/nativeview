cmake_minimum_required(VERSION 3.24)
project(nv_segmented_control_qt LANGUAGES C CXX)

if(NOT TARGET nv_segmented_control_qt)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_qt6()

  if(NOT TARGET nv::segmented_control_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_segmented_control_cxx")
  endif()

  set(_sources Widget.cpp)
  set(_libs nv::segmented_control_cxx Qt6::Widgets)
  if(TARGET Qt6::Quick)
    list(APPEND _sources Quick.cpp)
    list(APPEND _libs Qt6::Quick)
  endif()

  nv_define_desktop_component_module(
    TARGET nv_segmented_control_qt ALIAS nv::segmented_control_qt TOOLKIT QT
    SOURCES ${_sources} LIBS ${_libs}
  )
  if(TARGET Qt6::Quick)
    target_compile_definitions(nv_segmented_control_qt PUBLIC NV_QT_HAS_QUICK=1)
  endif()
endif()
