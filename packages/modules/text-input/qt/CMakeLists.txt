cmake_minimum_required(VERSION 3.24)
project(nv_text_input_qt LANGUAGES C CXX)

if(NOT TARGET nv_text_input_qt)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_qt6()

  if(NOT TARGET nv::text_input_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_text_input_cxx")
  endif()

  set(_sources NvQtWidgetTextInput.cpp)
  set(_libs nv::text_input_cxx Qt6::Widgets)
  if(TARGET Qt6::Quick)
    list(APPEND _sources NvQtQuickTextInput.cpp)
    list(APPEND _libs Qt6::Quick)
  endif()

  nv_define_desktop_component_module(
    TARGET nv_text_input_qt ALIAS nv::text_input_qt TOOLKIT QT
    SOURCES ${_sources} LIBS ${_libs}
  )
  if(TARGET Qt6::Quick)
    target_compile_definitions(nv_text_input_qt PUBLIC NV_QT_HAS_QUICK=1)
  endif()
endif()
