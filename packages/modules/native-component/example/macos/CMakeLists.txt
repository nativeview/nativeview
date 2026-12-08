cmake_minimum_required(VERSION 3.24)
project(nv_native_component_macos_showcase LANGUAGES C CXX OBJC OBJCXX)

set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_OBJC_STANDARD 11)
set(CMAKE_OBJC_STANDARD_REQUIRED ON)
set(CMAKE_OBJCXX_STANDARD 20)
set(CMAKE_OBJCXX_STANDARD_REQUIRED ON)

set(NV_HOST_CXX_BUILD_TESTS OFF CACHE BOOL "" FORCE)
set(NV_RUNTIME_NO_DEFAULT_FEATURES ON CACHE BOOL "" FORCE)

add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../../../backends/apple"
  "${CMAKE_CURRENT_BINARY_DIR}/backend-apple"
)
add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../apple"
  "${CMAKE_CURRENT_BINARY_DIR}/native-component-apple"
)

add_executable(native_component_macos_showcase main.mm)
target_compile_options(native_component_macos_showcase PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(native_component_macos_showcase PRIVATE
  nv::backend_apple
  nv::native_component_apple
  nv::host_test_support
  nv::runtime
  "-framework AppKit"
  "-framework Foundation"
  "-framework QuartzCore"
)

enable_testing()
add_test(
  NAME native_component_macos_self_test
  COMMAND native_component_macos_showcase --self-test
)
