cmake_minimum_required(VERSION 3.24)
project(nve_camera_apple LANGUAGES C CXX OBJC OBJCXX)

set(NVE_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../..")
set(NVE_APPLE_BACKEND_DIR "${NVE_REPO_ROOT}/packages/backends/apple")

include("${NVE_REPO_ROOT}/cxx/cmake/NveModuleCxx.cmake")

if(NOT TARGET nve_camera_apple_core)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/.." "${CMAKE_CURRENT_BINARY_DIR}/nve_camera_root")
endif()

nve_define_apple_view_module(
  NAME camera
  SOURCES NveAppleCamera.mm
)
target_link_libraries(nve_camera_apple PUBLIC nve::camera_apple_core)

if(PROJECT_IS_TOP_LEVEL)
  enable_testing()
  add_executable(nve_apple_camera_test
    tests/apple_camera_test.mm
    "${NVE_APPLE_BACKEND_DIR}/NveAppleValueBridge.mm"
  )
  set_target_properties(nve_apple_camera_test PROPERTIES OBJCXX_STANDARD 20 OBJCXX_STANDARD_REQUIRED ON)
  target_compile_options(nve_apple_camera_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
  target_link_libraries(nve_apple_camera_test PRIVATE nve::camera_apple)
  add_test(NAME apple_camera_test COMMAND nve_apple_camera_test)
endif()
