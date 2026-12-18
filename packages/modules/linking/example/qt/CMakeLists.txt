cmake_minimum_required(VERSION 3.20)
project(nativeview_linking_qt_showcase LANGUAGES C CXX)

set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

find_package(Qt6 REQUIRED COMPONENTS Widgets)

add_subdirectory("../../../../core/host-cxx" "${CMAKE_CURRENT_BINARY_DIR}/host-cxx")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../../cxx/cmake/NvRuntime.cmake")

add_executable(linking_qt_showcase
  main.cpp
  self_test.hpp
  ../../linux/core.c
  ../../linux/Core.cpp
)

target_include_directories(linking_qt_showcase PRIVATE
  "${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/include"
  "${CMAKE_CURRENT_SOURCE_DIR}/../../linux/include"
  "${CMAKE_CURRENT_SOURCE_DIR}/../../qt/include"
)

target_link_libraries(linking_qt_showcase PRIVATE
  nv_host_cxx
  nv_host_test_support
  nv::runtime
  Qt6::Widgets
)

target_compile_definitions(linking_qt_showcase PRIVATE QT_NO_KEYWORDS)
if(CMAKE_CXX_COMPILER_ID MATCHES "Clang|GNU")
  target_compile_options(linking_qt_showcase PRIVATE -Wall -Wextra -Werror)
endif()

enable_testing()
add_test(
  NAME linking_qt_self_test
  COMMAND $<TARGET_FILE:linking_qt_showcase> --self-test
)
set_tests_properties(linking_qt_self_test PROPERTIES
  ENVIRONMENT "QT_QPA_PLATFORM=offscreen"
)
