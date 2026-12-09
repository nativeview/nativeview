cmake_minimum_required(VERSION 3.24)
project(nv_blur_qt LANGUAGES C CXX)

if(NOT TARGET nv_blur_qt)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_qt6()

  if(NOT TARGET nv::blur_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_blur_cxx")
  endif()

  set(_sources Widget.cpp)
  set(_libs nv::blur_cxx Qt6::Widgets)
  if(TARGET Qt6::Quick)
    list(APPEND _sources Quick.cpp)
    list(APPEND _libs Qt6::Quick)
  endif()

  nv_define_desktop_component_module(
    TARGET nv_blur_qt ALIAS nv::blur_qt TOOLKIT QT
    SOURCES ${_sources} LIBS ${_libs}
  )
  if(TARGET Qt6::Quick)
    target_compile_definitions(nv_blur_qt PUBLIC NV_QT_HAS_QUICK=1)
  endif()

  option(NV_BLUR_QT_BUILD_TESTS "Build nv_blur_qt unit tests" ${PROJECT_IS_TOP_LEVEL})
  if(NV_BLUR_QT_BUILD_TESTS)
    enable_testing()
    add_executable(nv_blur_qt_test tests/component.cpp)
    set_target_properties(nv_blur_qt_test PROPERTIES
      CXX_STANDARD 20
      CXX_STANDARD_REQUIRED ON
      CXX_EXTENSIONS OFF
    )
    target_link_libraries(nv_blur_qt_test PRIVATE nv::blur_qt)
    nv_set_desktop_warnings(nv_blur_qt_test QT_MSVC)
    add_test(NAME nv_blur_qt COMMAND nv_blur_qt_test)
    set_tests_properties(nv_blur_qt PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_QUICK_BACKEND=software")
  endif()
endif()
