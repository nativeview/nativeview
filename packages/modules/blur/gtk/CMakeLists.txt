cmake_minimum_required(VERSION 3.24)
project(nv_blur_gtk LANGUAGES C CXX)

if(NOT TARGET nv_blur_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_gtk4()

  if(NOT TARGET nv::blur_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_blur_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_blur_gtk ALIAS nv::blur_gtk TOOLKIT GTK
    SOURCES Component.cpp LIBS nv::blur_cxx
  )

  option(NV_BLUR_GTK_BUILD_TESTS "Build nv_blur_gtk unit tests" ${PROJECT_IS_TOP_LEVEL})
  if(NV_BLUR_GTK_BUILD_TESTS)
    enable_testing()
    add_executable(nv_blur_gtk_test tests/component.cpp)
    set_target_properties(nv_blur_gtk_test PROPERTIES
      CXX_STANDARD 20
      CXX_STANDARD_REQUIRED ON
      CXX_EXTENSIONS OFF
    )
    target_link_libraries(nv_blur_gtk_test PRIVATE nv::blur_gtk)
    nv_set_desktop_warnings(nv_blur_gtk_test)
    add_test(NAME nv_blur_gtk COMMAND nv_blur_gtk_test)
  endif()
endif()
