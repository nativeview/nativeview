cmake_minimum_required(VERSION 3.24)
project(nv_companion_cxx_tests LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

option(NV_ENABLE_COMPANION "Build Companion runtime staticlib for C++ Companion tests" ON)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../../cxx/cmake/NvHostStack.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../../cxx/cmake/NvMsvc.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../../cxx/cmake/NvDesktopToolkits.cmake")

add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../windows"
  "${CMAKE_BINARY_DIR}/nv_companion_windows"
)
add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../gtk"
  "${CMAKE_BINARY_DIR}/nv_companion_gtk"
)

enable_testing()

add_executable(nv_companion_cxx_bridge_test bridge.cpp)
nv_set_desktop_warnings(nv_companion_cxx_bridge_test)
target_link_libraries(nv_companion_cxx_bridge_test PRIVATE
  nv::companion_windows
  nv::companion_gtk
  nv::host_cxx
  nv::runtime
)
if(APPLE)
  target_link_libraries(nv_companion_cxx_bridge_test PRIVATE "-framework JavaScriptCore")
endif()
nv_host_sanitize(nv_companion_windows nv_companion_gtk nv_companion_cxx_bridge_test)
if(TARGET nv_linking_win)
  nv_host_sanitize(nv_linking_win)
endif()
add_test(NAME companion_cxx_bridge_test COMMAND nv_companion_cxx_bridge_test)
