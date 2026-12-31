cmake_minimum_required(VERSION 3.24)
project(nv_ios_shell LANGUAGES C CXX OBJC OBJCXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_OBJC_STANDARD 11)
set(CMAKE_OBJC_STANDARD_REQUIRED ON)
set(CMAKE_OBJCXX_STANDARD 20)
set(CMAKE_OBJCXX_STANDARD_REQUIRED ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

if(IOS AND NOT DEFINED CMAKE_Swift_COMPILER_TARGET)
  set(_nv_swift_ios_ver "${CMAKE_OSX_DEPLOYMENT_TARGET}")
  if(NOT _nv_swift_ios_ver)
    set(_nv_swift_ios_ver "17.0")
  endif()
  set(_nv_swift_ios_arch "arm64")
  if(CMAKE_OSX_ARCHITECTURES)
    list(GET CMAKE_OSX_ARCHITECTURES 0 _nv_swift_ios_arch)
  endif()
  if(CMAKE_OSX_SYSROOT MATCHES "Simulator|iphonesimulator")
    set(CMAKE_Swift_COMPILER_TARGET "${_nv_swift_ios_arch}-apple-ios${_nv_swift_ios_ver}-simulator")
  else()
    set(CMAKE_Swift_COMPILER_TARGET "${_nv_swift_ios_arch}-apple-ios${_nv_swift_ios_ver}")
  endif()
endif()

set(NV_MODULES "svg;canvas;gpu-canvas;shader;image;glass;lottie;particles;text-input;button;toggle;progress;checkbox;slider;select;date-picker;time-picker;stepper;segmented-control;color-picker;context-menu;notifications;share;splash;web-auth" CACHE STRING "Semicolon-separated optional NV modules to link into host shells (e.g. svg;canvas;gpu-canvas;shader;image;glass;lottie;particles;text-input;button;toggle;progress;checkbox;slider;select;date-picker;time-picker;stepper;segmented-control;color-picker;context-menu;notifications;share;splash;web-auth;camera;video;webview)")

option(NV_ENABLE_COMPANION "Build iOS shell in Native View Companion mode" OFF)
if(NV_ENABLE_COMPANION)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/framework/companion/apple/Setup.cmake")
endif()

# `nv::host_cxx` + `nv::runtime`.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NvHostStack.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NvOsModules.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NvIosLinkManifest.cmake")
nv_add_apple_os_modules()

add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/backends/apple" "${CMAKE_BINARY_DIR}/nv_backend_apple")

option(NV_ENABLE_OS_MODULES "Enable Apple OS Direct-FFI modules on iOS" ON)
option(NV_ENABLE_E2E_PROBE "Compile self-terminating iOS Simulator E2E probe mode (NV_IOS_E2E_PROBE=1)" OFF)
option(NV_IOS_BUILD_STATIC_HOST "Compile shell objects and emit the link manifest for Xcode/iOS device apps" OFF)
set(NV_STATIC_APP_LIB "" CACHE FILEPATH "Optional static app archive linked directly into nv_ios_shell")

# Emit a plain iOS Simulator Mach-O executable (not an Xcode .app bundle) so `nv build -t ios-sim`
# can cache `<target_dir>/nv-hosts/ios-sim-shell-<profile>-ios<min>-<modules>/nv_ios_shell` across apps.
set(NV_IOS_SHELL_SOURCES
  main.mm
  OsModules.mm
  RCTNvComponentView.mm
  SceneDelegate.mm
)
if(NV_ENABLE_E2E_PROBE)
  list(APPEND NV_IOS_SHELL_SOURCES e2e/probe.mm e2e/probe_accessibility.mm e2e/probe_keyboard.mm e2e/probe_native_component.mm e2e/probe_press_focus.mm)
endif()
if(NV_IOS_BUILD_STATIC_HOST)
  add_library(nv_ios_shell_objects OBJECT ${NV_IOS_SHELL_SOURCES})
  set(_nv_ios_target nv_ios_shell_objects)
else()
  add_executable(nv_ios_shell ${NV_IOS_SHELL_SOURCES})
  set_target_properties(nv_ios_shell PROPERTIES MACOSX_BUNDLE FALSE)
  target_link_options(nv_ios_shell PRIVATE
    -Wl,-rpath,@executable_path/Frameworks
    $<$<OR:$<CONFIG:Release>,$<CONFIG:MinSizeRel>>:-Wl,-dead_strip>
  )
  set(_nv_ios_target nv_ios_shell)
endif()
target_compile_definitions(${_nv_ios_target} PRIVATE
  NV_ENABLE_OS_MODULES=$<BOOL:${NV_ENABLE_OS_MODULES}>
  NV_ENABLE_E2E_PROBE=$<BOOL:${NV_ENABLE_E2E_PROBE}>
  NV_ENABLE_COMPANION=$<BOOL:${NV_ENABLE_COMPANION}>
  NV_IOS_SHELL_LIBRARY=$<BOOL:${NV_IOS_BUILD_STATIC_HOST}>
)
target_compile_options(${_nv_ios_target} PRIVATE -fobjc-arc -Wall -Wextra -Werror)
target_link_libraries(${_nv_ios_target} PRIVATE nv::backend_apple)
if(NV_ENABLE_E2E_PROBE)
  target_link_libraries(${_nv_ios_target} PRIVATE nv::host_test_support)
endif()
if(NV_ENABLE_OS_MODULES)
  target_link_libraries(${_nv_ios_target} PRIVATE ${NV_APPLE_OS_MODULE_TARGETS})
endif()
nv_configure_host_modules(TARGET ${_nv_ios_target} HOST ios SCOPE PRIVATE)
# On iOS, `nv::updater_cabi` and `nv::ota_guest_cabi` build as STATIC libraries (zero standalone
# embedded third-party dylibs, complying with Apple TN2435).
option(NV_ENABLE_OTA_GUEST "Link nativeview-guest-wasm OTA guest runner when updater is enabled" ON)
nv_module_enabled(_nv_has_updater updater)
if(_nv_has_updater AND TARGET nv_updater_cabi)
  target_compile_definitions(${_nv_ios_target} PRIVATE NV_HAS_UPDATER=1)
  target_link_libraries(${_nv_ios_target} PRIVATE nv::updater_cabi)
  get_target_property(_nv_upd_type nv_updater_cabi TYPE)
  if(_nv_upd_type STREQUAL "SHARED_LIBRARY" AND NOT NV_IOS_BUILD_STATIC_HOST)
    add_custom_command(TARGET ${_nv_ios_target} POST_BUILD
      COMMAND "${CMAKE_COMMAND}" -E copy_if_different
        "$<TARGET_FILE:nv::updater_cabi>"
        "$<TARGET_FILE_DIR:${_nv_ios_target}>"
      COMMENT "Staging libnativeview_updater alongside nv_ios_shell")
  endif()
  set(_nv_ota_guest_cmake "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/framework/guest-wasm/cxx/NvOtaGuest.cmake")
  if(NV_ENABLE_OTA_GUEST AND EXISTS "${_nv_ota_guest_cmake}")
    include("${_nv_ota_guest_cmake}")
    if(TARGET nv_ota_guest_cabi)
      target_compile_definitions(${_nv_ios_target} PRIVATE NV_HAS_OTA_GUEST=1)
      target_link_libraries(${_nv_ios_target} PRIVATE nv::ota_guest_cabi)
      get_target_property(_nv_ota_type nv_ota_guest_cabi TYPE)
      if(_nv_ota_type STREQUAL "SHARED_LIBRARY" AND NOT NV_IOS_BUILD_STATIC_HOST)
        add_custom_command(TARGET ${_nv_ios_target} POST_BUILD
          COMMAND "${CMAKE_COMMAND}" -E copy_if_different
            "$<TARGET_FILE:nv::ota_guest_cabi>"
            "$<TARGET_FILE_DIR:${_nv_ios_target}>"
          COMMENT "Staging libnativeview_guest_wasm alongside nv_ios_shell")
      endif()
    endif()
  endif()
endif()
if(NV_STATIC_APP_LIB)
  if(NOT EXISTS "${NV_STATIC_APP_LIB}")
    message(FATAL_ERROR "nv_ios_shell: NV_STATIC_APP_LIB does not exist: '${NV_STATIC_APP_LIB}'")
  endif()
  target_link_libraries(${_nv_ios_target} PRIVATE "${NV_STATIC_APP_LIB}")
  target_compile_definitions(${_nv_ios_target} PRIVATE NV_STATIC_APP_LINKED=1)
endif()
if((NV_STATIC_APP_LIB OR NV_STATIC_APP) AND NOT NV_IOS_BUILD_STATIC_HOST)
  target_link_options(nv_ios_shell PRIVATE -Wl,-u,_nv_get_interface)
endif()
if(NV_ENABLE_COMPANION)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/framework/companion/apple" "${CMAKE_BINARY_DIR}/nv_companion_apple")
  target_link_libraries(${_nv_ios_target} PRIVATE nv::companion_apple)
endif()
if(NV_IOS_BUILD_STATIC_HOST)
  nv_write_ios_link_manifest(
    ${_nv_ios_target} nv_ios_shell_archive_inputs "${CMAKE_BINARY_DIR}/nv_ios_link_manifest.txt"
  )
endif()
