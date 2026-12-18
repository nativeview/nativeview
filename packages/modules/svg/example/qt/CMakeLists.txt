cmake_minimum_required(VERSION 3.24)
project(nv_svg_qt_showcase LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

set(NV_HOST_CXX_BUILD_TESTS OFF CACHE BOOL "" FORCE)
set(NV_SVG_CXX_BUILD_TESTS OFF CACHE BOOL "" FORCE)
set(NV_RUNTIME_SKIP_CARGO ON CACHE BOOL "" FORCE)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_find_qt6()

add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../qt"
  "${CMAKE_CURRENT_BINARY_DIR}/svg-qt"
)

add_executable(svg_qt_showcase main.cpp)
target_compile_definitions(svg_qt_showcase PRIVATE QT_NO_KEYWORDS)
target_link_libraries(svg_qt_showcase PRIVATE
  nv::svg_qt
  nv::host_test_support
  Qt6::Widgets
)
nv_set_desktop_warnings(svg_qt_showcase QT_MSVC)

enable_testing()
add_test(
  NAME svg_qt_self_test
  COMMAND svg_qt_showcase --self-test
)
set_tests_properties(svg_qt_self_test PROPERTIES
  ENVIRONMENT "QT_QPA_PLATFORM=offscreen"
)
