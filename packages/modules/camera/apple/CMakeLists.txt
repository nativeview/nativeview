cmake_minimum_required(VERSION 3.24)
project(nv_camera_apple LANGUAGES C CXX OBJC OBJCXX)

set(NV_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../..")
set(NV_APPLE_BACKEND_DIR "${NV_REPO_ROOT}/packages/backends/apple")

include("${NV_REPO_ROOT}/cxx/cmake/NvModuleCxx.cmake")

if(NOT TARGET nv_camera_apple_core)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/.." "${CMAKE_CURRENT_BINARY_DIR}/nv_camera_root")
endif()

nv_define_apple_view_module(
  NAME camera
  SOURCES NvAppleCamera.mm
)
target_link_libraries(nv_camera_apple PUBLIC nv::camera_apple_core)

if(PROJECT_IS_TOP_LEVEL)
  enable_testing()
  add_executable(nv_apple_camera_test
    tests/apple_camera_test.mm
    "${NV_APPLE_BACKEND_DIR}/NvAppleValueBridge.mm"
  )
  set_target_properties(nv_apple_camera_test PROPERTIES OBJCXX_STANDARD 20 OBJCXX_STANDARD_REQUIRED ON)
  target_compile_options(nv_apple_camera_test PRIVATE -fobjc-arc -Wall -Wextra -Werror)
  target_link_libraries(nv_apple_camera_test PRIVATE nv::camera_apple)
  add_test(NAME apple_camera_test COMMAND nv_apple_camera_test)
endif()
