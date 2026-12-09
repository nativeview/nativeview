cmake_minimum_required(VERSION 3.24)
project(nv_blur_windows LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvCodegen.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_ensure_abi_codegen()

if(NOT TARGET nv::blur_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_blur_cxx")
endif()

nv_define_desktop_component_module(
  TARGET nv_blur_windows ALIAS nv::blur_windows TOOLKIT WINDOWS
  SOURCES PaintComponent.cpp LIBS nv::blur_cxx WIN32_LIBS d2d1 dxguid
)

option(NV_BLUR_WINDOWS_BUILD_TESTS "Build nv_blur_windows unit tests" ${PROJECT_IS_TOP_LEVEL})
if(NV_BLUR_WINDOWS_BUILD_TESTS)
  enable_testing()
  add_executable(nv_blur_windows_test tests/paint_component.cpp)
  set_target_properties(nv_blur_windows_test PROPERTIES
    CXX_STANDARD 20
    CXX_STANDARD_REQUIRED ON
    CXX_EXTENSIONS OFF
  )
  target_link_libraries(nv_blur_windows_test PRIVATE nv::blur_windows)
  nv_set_desktop_warnings(nv_blur_windows_test)
  add_test(NAME nv_blur_windows COMMAND nv_blur_windows_test)
endif()
