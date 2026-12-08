cmake_minimum_required(VERSION 3.24)
project(nv_native_component_gtk_showcase LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

set(NV_HOST_CXX_BUILD_TESTS OFF CACHE BOOL "" FORCE)
set(NV_RUNTIME_NO_DEFAULT_FEATURES ON CACHE BOOL "" FORCE)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_find_gtk4()

add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../../../backends/gtk"
  "${CMAKE_CURRENT_BINARY_DIR}/backend-gtk"
)
add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../gtk"
  "${CMAKE_CURRENT_BINARY_DIR}/native-component-gtk"
)

add_executable(native_component_gtk_showcase main.cpp)
target_link_libraries(native_component_gtk_showcase PRIVATE
  nv::backend_gtk
  nv::native_component_gtk
  nv::host_test_support
  nv::runtime
  PkgConfig::GTK4
)
nv_set_desktop_warnings(native_component_gtk_showcase)

enable_testing()
add_test(
  NAME native_component_gtk_self_test
  COMMAND native_component_gtk_showcase --self-test
)
set_tests_properties(native_component_gtk_self_test PROPERTIES
  SKIP_RETURN_CODE 77
)
