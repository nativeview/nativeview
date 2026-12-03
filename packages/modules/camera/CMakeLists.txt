cmake_minimum_required(VERSION 3.24)
project(nve_camera LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveModuleCxx.cmake")

nve_define_cxx_abi_target(NAME camera)

get_property(_nve_cam_langs GLOBAL PROPERTY ENABLED_LANGUAGES)
if(APPLE AND "OBJC" IN_LIST _nve_cam_langs AND NOT TARGET nve_camera_apple_core)
  add_library(nve_camera_apple_core STATIC EXCLUDE_FROM_ALL
    apple/Sources/NveCameraAppleCore/nve_camera_apple_ops.m
    apple/Sources/NveCameraAppleCore/nve_camera_apple_continuity.m
    apple/Sources/NveCameraAppleCore/nve_camera_apple_effects.m
    apple/Sources/NveCameraAppleCore/nve_camera_apple_discovery.m
    apple/Sources/NveCameraAppleCore/nve_camera_apple_format.m
    apple/Sources/NveCameraAppleCore/nve_camera_apple_session.m
    apple/Sources/NveCameraAppleCore/nve_camera_apple_controls.m
    apple/Sources/NveCameraAppleCore/nve_camera_apple_preview.m
    apple/Sources/NveCameraAppleCore/nve_camera_apple_photo.m
    apple/Sources/NveCameraAppleCore/nve_camera_apple_photo_exif.m
    apple/Sources/NveCameraAppleCore/nve_camera_apple_snapshot.m
    apple/Sources/NveCameraAppleCore/nve_camera_apple_recorder.m
    apple/Sources/NveCameraAppleCore/nve_camera_apple_recorder_api.m
    apple/Sources/NveCameraAppleCore/nve_camera_apple_frame.m
  )
  add_library(nve::camera_apple_core ALIAS nve_camera_apple_core)
  set_target_properties(nve_camera_apple_core PROPERTIES
    OBJC_STANDARD 11
    OBJC_STANDARD_REQUIRED ON
    AUTOMOC OFF
  )
  target_include_directories(nve_camera_apple_core
    PUBLIC
      "${CMAKE_CURRENT_SOURCE_DIR}"
      "${CMAKE_CURRENT_SOURCE_DIR}/apple"
      "${CMAKE_CURRENT_SOURCE_DIR}/apple/Sources/NveCameraAppleCore/include"
    PRIVATE
      "${CMAKE_CURRENT_SOURCE_DIR}/apple/Sources/NveCameraAppleCore"
  )
  target_compile_options(nve_camera_apple_core PRIVATE -fobjc-arc -Wall -Wextra -Werror)
  target_link_libraries(nve_camera_apple_core PUBLIC
    nve::camera_cxx
    "-framework Foundation"
    "-framework AVFoundation"
    "-framework CoreMedia"
    "-framework CoreVideo"
    "-framework ImageIO"
    "-framework QuartzCore"
    "-framework VideoToolbox"
  )
  if(IOS)
    target_link_libraries(nve_camera_apple_core PUBLIC "-framework UIKit")
  else()
    target_link_libraries(nve_camera_apple_core PUBLIC "-framework AppKit")
  endif()
endif()

if(WIN32 AND NOT TARGET nve_camera_win_core)
  add_library(nve_camera_win_core STATIC EXCLUDE_FROM_ALL
    windows/nve_camera_win_logic.c
    windows/nve_camera_win_core_state.c
    windows/nve_camera_win_ops.c
    windows/nve_camera_win_discovery.c
    windows/nve_camera_win_d3d11.c
    windows/nve_camera_win_frame.c
    windows/nve_camera_win_format.c
    windows/nve_camera_win_session.c
    windows/nve_camera_win_controls.c
    windows/nve_camera_win_capture.c
    windows/nve_camera_win_recorder.c
  )
  add_library(nve::camera_win_core ALIAS nve_camera_win_core)
  set_target_properties(nve_camera_win_core PROPERTIES
    C_STANDARD 11
    C_STANDARD_REQUIRED ON
    AUTOMOC OFF
  )
  target_include_directories(nve_camera_win_core
    PUBLIC
      "${CMAKE_CURRENT_SOURCE_DIR}/windows/include"
    PRIVATE
      "${CMAKE_CURRENT_SOURCE_DIR}/windows"
  )
  if(MSVC)
    target_compile_definitions(nve_camera_win_core PRIVATE _CRT_SECURE_NO_WARNINGS=1)
    target_compile_options(nve_camera_win_core PRIVATE /W4 /WX /utf-8)
  else()
    target_compile_options(nve_camera_win_core PRIVATE -Wall -Wextra -Werror)
  endif()
  target_link_libraries(nve_camera_win_core PUBLIC
    nve::camera_cxx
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

if(UNIX AND NOT APPLE AND NOT TARGET nve_camera_linux_core)
  add_library(nve_camera_linux_core STATIC EXCLUDE_FROM_ALL
    linux/nve_camera_linux_logic.c
    linux/nve_camera_linux_policy.c
    linux/nve_camera_linux_discovery.c
    linux/nve_camera_linux_ops.c
    linux/nve_camera_linux_session.c
    linux/nve_camera_linux_frame.c
    linux/nve_camera_linux_controls.c
    linux/nve_camera_linux_portal.c
    linux/nve_camera_linux_pipewire_discovery.c
    linux/nve_camera_linux_pipewire.c
    linux/nve_camera_linux_v4l2.c
    linux/nve_camera_linux_v4l2_controls.c
    linux/nve_camera_linux_jpeg.c
    linux/nve_camera_linux_capture.c
  )
  add_library(nve::camera_linux_core ALIAS nve_camera_linux_core)
  set_target_properties(nve_camera_linux_core PROPERTIES
    C_STANDARD 11
    C_STANDARD_REQUIRED ON
    C_EXTENSIONS ON
    AUTOMOC OFF
  )
  target_include_directories(nve_camera_linux_core
    PUBLIC
      "${CMAKE_CURRENT_SOURCE_DIR}"
      "${CMAKE_CURRENT_SOURCE_DIR}/linux"
      "${CMAKE_CURRENT_SOURCE_DIR}/linux/include"
    PRIVATE
      "${CMAKE_CURRENT_SOURCE_DIR}/linux"
  )
  target_compile_options(nve_camera_linux_core PRIVATE -Wall -Wextra -Werror)
  target_link_libraries(nve_camera_linux_core PUBLIC nve::camera_cxx pthread m)

  find_package(PkgConfig QUIET)
  if(PkgConfig_FOUND)
    pkg_check_modules(NVE_CAM_PIPEWIRE QUIET IMPORTED_TARGET libpipewire-0.3)
    if(NVE_CAM_PIPEWIRE_FOUND)
      target_compile_definitions(nve_camera_linux_core PRIVATE NVE_CAMERA_LINUX_HAS_PIPEWIRE=1)
      target_include_directories(nve_camera_linux_core SYSTEM PRIVATE ${NVE_CAM_PIPEWIRE_INCLUDE_DIRS})
      target_link_libraries(nve_camera_linux_core PRIVATE PkgConfig::NVE_CAM_PIPEWIRE)
    endif()
    pkg_check_modules(NVE_CAM_GIO QUIET IMPORTED_TARGET gio-2.0)
    if(NVE_CAM_GIO_FOUND)
      target_compile_definitions(nve_camera_linux_core PRIVATE NVE_CAMERA_LINUX_HAS_GIO=1)
      target_include_directories(nve_camera_linux_core SYSTEM PRIVATE ${NVE_CAM_GIO_INCLUDE_DIRS})
      target_link_libraries(nve_camera_linux_core PRIVATE PkgConfig::NVE_CAM_GIO)
    endif()
  endif()
endif()
