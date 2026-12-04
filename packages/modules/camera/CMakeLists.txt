cmake_minimum_required(VERSION 3.24)
project(nativeview_camera LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_cxx_abi_target(NAME camera)

get_property(_nv_cam_langs GLOBAL PROPERTY ENABLED_LANGUAGES)
if(APPLE AND "OBJC" IN_LIST _nv_cam_langs AND NOT TARGET nv_camera_apple_core)
  add_library(nv_camera_apple_core STATIC EXCLUDE_FROM_ALL
    apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_ops.m
    apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_continuity.m
    apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_effects.m
    apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_discovery.m
    apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_format.m
    apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_session.m
    apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_controls.m
    apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_preview.m
    apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_photo.m
    apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_photo_exif.m
    apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_snapshot.m
    apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_recorder.m
    apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_recorder_api.m
    apple/Sources/NativeViewCameraAppleCore/nv_camera_apple_frame.m
  )
  add_library(nv::camera_apple_core ALIAS nv_camera_apple_core)
  set_target_properties(nv_camera_apple_core PROPERTIES
    OBJC_STANDARD 11
    OBJC_STANDARD_REQUIRED ON
    AUTOMOC OFF
  )
  target_include_directories(nv_camera_apple_core
    PUBLIC
      "${CMAKE_CURRENT_SOURCE_DIR}"
      "${CMAKE_CURRENT_SOURCE_DIR}/apple"
      "${CMAKE_CURRENT_SOURCE_DIR}/apple/Sources/NativeViewCameraAppleCore/include"
    PRIVATE
      "${CMAKE_CURRENT_SOURCE_DIR}/apple/Sources/NativeViewCameraAppleCore"
  )
  target_compile_options(nv_camera_apple_core PRIVATE -fobjc-arc -Wall -Wextra -Werror)
  target_link_libraries(nv_camera_apple_core PUBLIC
    nv::camera_cxx
    "-framework Foundation"
    "-framework AVFoundation"
    "-framework CoreMedia"
    "-framework CoreVideo"
    "-framework ImageIO"
    "-framework QuartzCore"
    "-framework VideoToolbox"
  )
  if(IOS)
    target_link_libraries(nv_camera_apple_core PUBLIC "-framework UIKit")
  else()
    target_link_libraries(nv_camera_apple_core PUBLIC "-framework AppKit")
  endif()
endif()

if(WIN32 AND NOT TARGET nv_camera_win_core)
  add_library(nv_camera_win_core STATIC EXCLUDE_FROM_ALL
    windows/nv_camera_win_logic.c
    windows/nv_camera_win_core_state.c
    windows/nv_camera_win_ops.c
    windows/nv_camera_win_discovery.c
    windows/nv_camera_win_d3d11.c
    windows/nv_camera_win_frame.c
    windows/nv_camera_win_format.c
    windows/nv_camera_win_session.c
    windows/nv_camera_win_controls.c
    windows/nv_camera_win_capture.c
    windows/nv_camera_win_recorder.c
  )
  add_library(nv::camera_win_core ALIAS nv_camera_win_core)
  set_target_properties(nv_camera_win_core PROPERTIES
    C_STANDARD 11
    C_STANDARD_REQUIRED ON
    AUTOMOC OFF
  )
  target_include_directories(nv_camera_win_core
    PUBLIC
      "${CMAKE_CURRENT_SOURCE_DIR}/windows/include"
    PRIVATE
      "${CMAKE_CURRENT_SOURCE_DIR}/windows"
  )
  if(MSVC)
    target_compile_definitions(nv_camera_win_core PRIVATE _CRT_SECURE_NO_WARNINGS=1)
    target_compile_options(nv_camera_win_core PRIVATE /W4 /WX /utf-8)
  else()
    target_compile_options(nv_camera_win_core PRIVATE -Wall -Wextra -Werror)
  endif()
  target_link_libraries(nv_camera_win_core PUBLIC
    nv::camera_cxx
    mf
    mfplat
    mfreadwrite
    mfuuid
    d3d11
    dxgi
    dxguid
    ole32
    oleaut32
    uuid
    shlwapi
    propsys
    windowscodecs
    strmiids
    advapi32
  )
endif()

if(UNIX AND NOT APPLE AND NOT TARGET nv_camera_linux_core)
  add_library(nv_camera_linux_core STATIC EXCLUDE_FROM_ALL
    linux/nv_camera_linux_logic.c
    linux/nv_camera_linux_policy.c
    linux/nv_camera_linux_discovery.c
    linux/nv_camera_linux_ops.c
    linux/nv_camera_linux_session.c
    linux/nv_camera_linux_frame.c
    linux/nv_camera_linux_controls.c
    linux/nv_camera_linux_portal.c
    linux/nv_camera_linux_pipewire_discovery.c
    linux/nv_camera_linux_pipewire.c
    linux/nv_camera_linux_v4l2.c
    linux/nv_camera_linux_v4l2_controls.c
    linux/nv_camera_linux_jpeg.c
    linux/nv_camera_linux_capture.c
  )
  add_library(nv::camera_linux_core ALIAS nv_camera_linux_core)
  set_target_properties(nv_camera_linux_core PROPERTIES
    C_STANDARD 11
    C_STANDARD_REQUIRED ON
    C_EXTENSIONS ON
    AUTOMOC OFF
  )
  target_include_directories(nv_camera_linux_core
    PUBLIC
      "${CMAKE_CURRENT_SOURCE_DIR}"
      "${CMAKE_CURRENT_SOURCE_DIR}/linux"
      "${CMAKE_CURRENT_SOURCE_DIR}/linux/include"
    PRIVATE
      "${CMAKE_CURRENT_SOURCE_DIR}/linux"
  )
  target_compile_options(nv_camera_linux_core PRIVATE -Wall -Wextra -Werror)
  target_link_libraries(nv_camera_linux_core PUBLIC nv::camera_cxx pthread m)

  find_package(PkgConfig QUIET)
  if(PkgConfig_FOUND)
    pkg_check_modules(NV_CAM_PIPEWIRE QUIET IMPORTED_TARGET libpipewire-0.3)
    if(NV_CAM_PIPEWIRE_FOUND)
      target_compile_definitions(nv_camera_linux_core PRIVATE NV_CAMERA_LINUX_HAS_PIPEWIRE=1)
      target_include_directories(nv_camera_linux_core SYSTEM PRIVATE ${NV_CAM_PIPEWIRE_INCLUDE_DIRS})
      target_link_libraries(nv_camera_linux_core PRIVATE PkgConfig::NV_CAM_PIPEWIRE)
    endif()
    pkg_check_modules(NV_CAM_GIO QUIET IMPORTED_TARGET gio-unix-2.0)
    if(NV_CAM_GIO_FOUND)
      target_compile_definitions(nv_camera_linux_core PRIVATE NV_CAMERA_LINUX_HAS_GIO=1)
      target_include_directories(nv_camera_linux_core SYSTEM PRIVATE ${NV_CAM_GIO_INCLUDE_DIRS})
      target_link_libraries(nv_camera_linux_core PRIVATE PkgConfig::NV_CAM_GIO)
    endif()
  endif()
endif()
