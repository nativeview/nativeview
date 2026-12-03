cmake_minimum_required(VERSION 3.24)
project(nve_ios_shell LANGUAGES C CXX OBJC OBJCXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_OBJC_STANDARD 11)
set(CMAKE_OBJC_STANDARD_REQUIRED ON)
set(CMAKE_OBJCXX_STANDARD 20)
set(CMAKE_OBJCXX_STANDARD_REQUIRED ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

# `nve::host_cxx` + `nve::runtime` + `nve::canvas_cxx` + `nve::svg_cxx`.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NveHostStack.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NveOsModules.cmake")
nve_add_apple_os_modules()

set(NVE_APPLE_COMMON_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../apple-common")
set(NVE_APPLE_CORE_DIR "${NVE_APPLE_COMMON_DIR}/Sources/NveAppleCore")

option(NVE_ENABLE_OS_MODULES "Enable Apple OS Direct-FFI modules on iOS" ON)

add_library(nve_ios_shell_lib STATIC
  "${NVE_APPLE_CORE_DIR}/nve_apple_cg_draw_core.m"
  "${NVE_APPLE_CORE_DIR}/nve_apple_image_decoder.m"
  "${NVE_APPLE_CORE_DIR}/nve_apple_image_core.m"
  "${NVE_APPLE_CORE_DIR}/nve_apple_text_core.m"
  "${NVE_APPLE_CORE_DIR}/nve_apple_text_hints_core.m"
  "${NVE_APPLE_COMMON_DIR}/NveAppleImageCache.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleValueBridge.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleSupport.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleTextLayout.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleTextInputHints.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleKeyboardObserver.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleCanvasView.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleSvgView.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleSceneNodes.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleSceneReconciler.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleTopLayer.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleComponentHost.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleComponentHost+MemoryPressure.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleComponentHost+Session.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleComponentHost+TopLayer.mm"
  "${NVE_APPLE_COMMON_DIR}/NveAppleComponentViewBase.mm"
  RCTNveComponentView.mm
)
target_compile_definitions(nve_ios_shell_lib PUBLIC
  NVE_ENABLE_OS_MODULES=$<BOOL:${NVE_ENABLE_OS_MODULES}>
)
target_include_directories(nve_ios_shell_lib PUBLIC
  ${CMAKE_CURRENT_SOURCE_DIR}
  ${NVE_APPLE_COMMON_DIR}
  "${NVE_APPLE_CORE_DIR}/include"
)
target_compile_options(nve_ios_shell_lib PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nve_ios_shell_lib PUBLIC
  nve::runtime
  nve::app_scene_apple
  nve::canvas_cxx
  nve::svg_cxx
  "-framework UIKit"
  "-framework Foundation"
  "-framework QuartzCore"
  "-framework CoreGraphics"
  "-framework CoreText"
  "-framework ImageIO"
)
# Keep Objective-C categories (e.g. `NveAppleComponentHost (Session)`) of this static library.
target_link_options(nve_ios_shell_lib INTERFACE -ObjC)

# Emit a plain iOS Simulator Mach-O executable (not an Xcode .app bundle) so `nve build -t ios-sim`
# can cache `<target_dir>/nve-hosts/ios-sim-shell-<profile>-ios<min>-<modules>/nve_ios_shell` across apps.
add_executable(nve_ios_shell main.mm NveIosOsModules.mm)
set_target_properties(nve_ios_shell PROPERTIES MACOSX_BUNDLE FALSE)
target_compile_options(nve_ios_shell PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(nve_ios_shell PRIVATE nve_ios_shell_lib)
if(NVE_ENABLE_OS_MODULES)
  target_link_libraries(nve_ios_shell PRIVATE ${NVE_APPLE_OS_MODULE_TARGETS})
endif()
nve_configure_host_modules(TARGET nve_ios_shell HOST ios SCOPE PRIVATE)
