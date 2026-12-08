cmake_minimum_required(VERSION 3.24)
project(nv_native_component_qt_showcase LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

set(NV_HOST_CXX_BUILD_TESTS OFF CACHE BOOL "" FORCE)
set(NV_RUNTIME_NO_DEFAULT_FEATURES ON CACHE BOOL "" FORCE)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_find_qt6()

add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../../../backends/qt"
  "${CMAKE_CURRENT_BINARY_DIR}/backend-qt"
)
add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../qt"
  "${CMAKE_CURRENT_BINARY_DIR}/native-component-qt"
)

add_executable(native_component_qt_showcase main.cpp)
target_compile_definitions(native_component_qt_showcase PRIVATE QT_NO_KEYWORDS)
target_link_libraries(native_component_qt_showcase PRIVATE
  nv::backend_qt
  nv::native_component_qt
  nv::host_test_support
  nv::runtime
  Qt6::Widgets
)
nv_set_desktop_warnings(native_component_qt_showcase QT_MSVC)

enable_testing()
add_test(
  NAME native_component_qt_self_test
  COMMAND native_component_qt_showcase --self-test
)
set_tests_properties(native_component_qt_self_test PROPERTIES
  ENVIRONMENT "QT_QPA_PLATFORM=offscreen"
)
