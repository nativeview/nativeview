cmake_minimum_required(VERSION 3.24)
project(nv_filesystem_qt_showcase LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

if(APPLE)
  foreach(_nv_qt_hint IN ITEMS
      "/opt/homebrew/opt/qt" "/opt/homebrew/opt/qtbase"
      "/usr/local/opt/qt" "/usr/local/opt/qtbase")
    if(EXISTS "${_nv_qt_hint}/lib/cmake/Qt6")
      list(PREPEND CMAKE_PREFIX_PATH "${_nv_qt_hint}")
    endif()
  endforeach()
endif()

find_package(Qt6 REQUIRED COMPONENTS Widgets)

set(NV_HOST_CXX_BUILD_TESTS OFF CACHE BOOL "" FORCE)
add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../../../core/host-cxx"
  "${CMAKE_CURRENT_BINARY_DIR}/host-cxx"
)

add_executable(filesystem_qt_showcase
  main.cpp
  "${CMAKE_CURRENT_SOURCE_DIR}/../../qt/Core.cpp"
)

target_compile_definitions(filesystem_qt_showcase PRIVATE QT_NO_KEYWORDS)
target_include_directories(filesystem_qt_showcase PRIVATE
  "${CMAKE_CURRENT_SOURCE_DIR}/.."
  "${CMAKE_CURRENT_SOURCE_DIR}/../../qt/include"
  "${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/include"
  "${CMAKE_CURRENT_SOURCE_DIR}/../../../../../cxx/include"
)

target_link_libraries(filesystem_qt_showcase PRIVATE
  nv_host_cxx
  nv_host_test_support
  Qt6::Widgets
)

if(MSVC)
  target_compile_options(filesystem_qt_showcase PRIVATE /W4 /WX)
else()
  target_compile_options(filesystem_qt_showcase PRIVATE -Wall -Wextra -Werror)
endif()

enable_testing()
add_test(
  NAME filesystem_qt_self_test
  COMMAND filesystem_qt_showcase --self-test
)
set_tests_properties(filesystem_qt_self_test PROPERTIES
  ENVIRONMENT "QT_QPA_PLATFORM=offscreen"
)
