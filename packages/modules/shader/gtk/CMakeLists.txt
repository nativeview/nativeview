cmake_minimum_required(VERSION 3.24)
project(nv_shader_gtk LANGUAGES C CXX)

if(NOT TARGET nv_shader_gtk)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_gtk4()

  if(NOT TARGET nv::shader_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_shader_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_shader_gtk ALIAS nv::shader_gtk TOOLKIT GTK
    SOURCES PaintComponent.cpp LIBS nv::shader_cxx
  )

  pkg_check_modules(EPOXY QUIET IMPORTED_TARGET epoxy)
  if(EPOXY_FOUND)
    target_link_libraries(nv_shader_gtk PRIVATE PkgConfig::EPOXY)
    target_compile_definitions(nv_shader_gtk PRIVATE NV_GTK_HAS_EPOXY=1)
  endif()

  option(NV_SHADER_GTK_BUILD_TESTS "Build nv_shader_gtk unit tests" ${PROJECT_IS_TOP_LEVEL})
  if(NV_SHADER_GTK_BUILD_TESTS)
    enable_testing()
    add_executable(nv_shader_gtk_test tests/paint_component.cpp)
    set_target_properties(nv_shader_gtk_test PROPERTIES
      CXX_STANDARD 20
      CXX_STANDARD_REQUIRED ON
      CXX_EXTENSIONS OFF
    )
    target_link_libraries(nv_shader_gtk_test PRIVATE nv::shader_gtk)
    nv_set_desktop_warnings(nv_shader_gtk_test)
    add_test(NAME nv_shader_gtk COMMAND nv_shader_gtk_test)
  endif()
endif()
