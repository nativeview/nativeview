cmake_minimum_required(VERSION 3.24)
project(nve_text_input_qt LANGUAGES C CXX)

if(NOT TARGET nve_text_input_qt)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveDesktopToolkits.cmake")
  nve_find_qt6()

  if(NOT TARGET nve::text_input_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nve_text_input_cxx")
  endif()

  set(_sources NveQtWidgetTextInput.cpp)
  set(_libs nve::text_input_cxx Qt6::Widgets)
  if(TARGET Qt6::Quick)
    list(APPEND _sources NveQtQuickTextInput.cpp)
    list(APPEND _libs Qt6::Quick)
  endif()

  nve_define_desktop_component_module(
    TARGET nve_text_input_qt ALIAS nve::text_input_qt TOOLKIT QT
    SOURCES ${_sources} LIBS ${_libs}
  )
  if(TARGET Qt6::Quick)
    target_compile_definitions(nve_text_input_qt PUBLIC NVE_QT_HAS_QUICK=1)
  endif()
endif()
