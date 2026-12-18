cmake_minimum_required(VERSION 3.22)
project(nv_camera_barcode_jni LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)

get_filename_component(NV_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../../.." ABSOLUTE)
set(NV_CAMERA_CXX_INC "${NV_REPO_ROOT}/packages/modules/camera/cxx/include")

# Object library consumers link alongside the app's Rust shared library exporting
# `nv_camera_decode_qr_luma_strided_into`.
add_library(nv_camera_barcode_jni OBJECT Barcode.cpp)
target_include_directories(nv_camera_barcode_jni PUBLIC "${NV_CAMERA_CXX_INC}")
if(NOT MSVC)
  target_compile_options(nv_camera_barcode_jni PRIVATE -Wall -Wextra -Werror)
endif()

if(ANDROID)
  # Bundle `Java_io_github_nativeview_camera_NativeBarcodeDecoder_nativeDecodeQrLumaDirect` into
  # `libnv_camera_barcode_jni.so` inside `nativeview-camera-android`'s AAR. When
  # `NV_CAMERA_RUST_STATICLIB` is provided (e.g. standalone showcase builds), link the Rust
  # `nativeview-camera` staticlib directly; otherwise `nv_camera_decode_qr_luma_strided_into`
  # resolves dynamically from the host/app Rust shared library at runtime.
  add_library(nv_camera_barcode_jni_shared SHARED $<TARGET_OBJECTS:nv_camera_barcode_jni>)
  set_target_properties(nv_camera_barcode_jni_shared PROPERTIES OUTPUT_NAME "nv_camera_barcode_jni")
  if(DEFINED NV_CAMERA_RUST_STATICLIB AND EXISTS "${NV_CAMERA_RUST_STATICLIB}")
    target_link_libraries(nv_camera_barcode_jni_shared PRIVATE "${NV_CAMERA_RUST_STATICLIB}" log dl m)
  else()
    target_link_options(nv_camera_barcode_jni_shared PRIVATE "-Wl,--unresolved-symbols=ignore-all")
  endif()
else()
  find_package(JNI REQUIRED)
  target_include_directories(nv_camera_barcode_jni PRIVATE ${JNI_INCLUDE_DIRS})

  include(CTest)
  if(BUILD_TESTING)
    find_program(NV_CARGO cargo HINTS "$ENV{CARGO_HOME}/bin" "$ENV{HOME}/.cargo/bin")
    if(NV_CARGO)
      if(DEFINED ENV{CARGO_TARGET_DIR} AND NOT "$ENV{CARGO_TARGET_DIR}" STREQUAL "")
        set(_nv_cam_target_dir "$ENV{CARGO_TARGET_DIR}")
      else()
        set(_nv_cam_target_dir "${NV_REPO_ROOT}/target")
      endif()
      if(APPLE)
        set(_nv_cam_cdylib "${_nv_cam_target_dir}/debug/libnativeview_camera.dylib")
        set(_nv_cam_link_flags -C link-arg=-Wl,-install_name,@rpath/libnativeview_camera.dylib)
      elseif(WIN32)
        set(_nv_cam_cdylib "${_nv_cam_target_dir}/debug/nativeview_camera.dll")
        set(_nv_cam_link_flags)
      else()
        set(_nv_cam_cdylib "${_nv_cam_target_dir}/debug/libnativeview_camera.so")
        set(_nv_cam_link_flags -C link-arg=-Wl,-soname,libnativeview_camera.so)
      endif()

      add_custom_target(nv_camera_barcode_rust_cdylib
        COMMAND "${NV_CARGO}" rustc --locked -p nativeview-camera --lib --crate-type cdylib -- ${_nv_cam_link_flags}
        WORKING_DIRECTORY "${NV_REPO_ROOT}"
        BYPRODUCTS "${_nv_cam_cdylib}"
        COMMENT "Building nativeview-camera cdylib for barcode JNI test"
        VERBATIM)

      add_library(nv_camera_barcode_jni_test SHARED $<TARGET_OBJECTS:nv_camera_barcode_jni>)
      add_dependencies(nv_camera_barcode_jni_test nv_camera_barcode_rust_cdylib)
      target_link_libraries(nv_camera_barcode_jni_test PRIVATE "${_nv_cam_cdylib}")
      if(APPLE)
        set_target_properties(nv_camera_barcode_jni_test PROPERTIES
          BUILD_RPATH "${_nv_cam_target_dir}/debug")
      elseif(UNIX)
        set_target_properties(nv_camera_barcode_jni_test PROPERTIES
          BUILD_RPATH "${_nv_cam_target_dir}/debug")
      endif()
    endif()
  endif()
endif()
