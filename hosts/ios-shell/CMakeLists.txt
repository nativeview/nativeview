cmake_minimum_required(VERSION 3.24)
project(nve_ios_shell LANGUAGES C CXX OBJC OBJCXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_OBJC_STANDARD 11)
set(CMAKE_OBJC_STANDARD_REQUIRED ON)
set(CMAKE_OBJCXX_STANDARD 20)
set(CMAKE_OBJCXX_STANDARD_REQUIRED ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

set(NVE_MODULES "svg;canvas;image;text-input" CACHE STRING "Semicolon-separated optional NVE modules to link into host shells (e.g. svg;canvas;image;text-input;camera;blur;video;webview)")

# `nve::host_cxx` + `nve::runtime`.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NveHostStack.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NveOsModules.cmake")
nve_add_apple_os_modules()

add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/backends/apple" "${CMAKE_BINARY_DIR}/nve_backend_apple")

option(NVE_ENABLE_OS_MODULES "Enable Apple OS Direct-FFI modules on iOS" ON)

# Emit a plain iOS Simulator Mach-O executable (not an Xcode .app bundle) so `nve build -t ios-sim`
# can cache `<target_dir>/nve-hosts/ios-sim-shell-<profile>-ios<min>-<modules>/nve_ios_shell` across apps.
add_executable(nve_ios_shell
  main.mm
  NveIosOsModules.mm
  RCTNveComponentView.mm
)
set_target_properties(nve_ios_shell PROPERTIES MACOSX_BUNDLE FALSE)
target_compile_definitions(nve_ios_shell PRIVATE
  NVE_ENABLE_OS_MODULES=$<BOOL:${NVE_ENABLE_OS_MODULES}>
)
target_include_directories(nve_ios_shell PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
target_compile_options(nve_ios_shell PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nve_ios_shell PRIVATE nve::backend_apple)
if(NVE_ENABLE_OS_MODULES)
  target_link_libraries(nve_ios_shell PRIVATE ${NVE_APPLE_OS_MODULE_TARGETS})
endif()
nve_configure_host_modules(TARGET nve_ios_shell HOST ios SCOPE PRIVATE)
