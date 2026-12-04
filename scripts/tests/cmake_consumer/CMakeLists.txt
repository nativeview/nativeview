cmake_minimum_required(VERSION 3.24)
project(nv_cmake_consumer LANGUAGES C CXX)

option(NV_USE_FIND_PACKAGE "Consume nativeview via find_package(nativeview REQUIRED) instead of FetchContent" OFF)
set(NV_SDK_ARCHIVE "" CACHE FILEPATH "Path or URL to nativeview-sdk-vX.Y.Z.tar.{gz,zst} for FetchContent")
set(NV_SDK_DIR "" CACHE PATH "Path to an unpacked (potentially read-only) nativeview SDK directory for FetchContent")

if(NV_USE_FIND_PACKAGE)
  find_package(nativeview 0.1.0 REQUIRED)
else()
  include(FetchContent)
  if(NV_SDK_DIR)
    FetchContent_Declare(
      nativeview
      SOURCE_DIR "${NV_SDK_DIR}"
    )
  elseif(NV_SDK_ARCHIVE)
    FetchContent_Declare(
      nativeview
      URL "${NV_SDK_ARCHIVE}"
      DOWNLOAD_EXTRACT_TIMESTAMP TRUE
    )
  else()
    message(FATAL_ERROR
      "nv_cmake_consumer: pass -DNV_SDK_ARCHIVE=<path-to-nativeview-sdk.tar.gz>, "
      "-DNV_SDK_DIR=<unpacked-sdk-dir>, or -DNV_USE_FIND_PACKAGE=ON"
    )
  endif()
  FetchContent_MakeAvailable(nativeview)

  if(NOT NV_SKIP_CODEGEN)
    message(FATAL_ERROR "Expected NV_SKIP_CODEGEN=ON when consuming packaged SDK with sdk-manifest.json")
  endif()
  if(NOT NV_RUNTIME_SKIP_CARGO)
    message(FATAL_ERROR "Expected NV_RUNTIME_SKIP_CARGO=ON for zero-Rust SDK consumer")
  endif()
endif()

if(NOT TARGET nativeview::host_cxx)
  message(FATAL_ERROR "Expected target nativeview::host_cxx to be defined")
endif()
if(NOT TARGET nativeview::runtime)
  message(FATAL_ERROR "Expected target nativeview::runtime to be defined")
endif()
if(NOT TARGET nativeview::clipboard_cxx)
  message(FATAL_ERROR "Expected Wave 1 Direct-FFI target nativeview::clipboard_cxx to be defined")
endif()

# When a prebuilt runtime library was explicitly supplied or auto-detected under
# `${NV_SDK_ROOT}/lib/<triple>/`, verify `nativeview::runtime` resolved to an IMPORTED library.
if(NV_EXPECT_PREBUILT_RUNTIME)
  get_target_property(_rt_aliased nativeview::runtime ALIASED_TARGET)
  if(_rt_aliased)
    set(_rt_target "${_rt_aliased}")
  else()
    set(_rt_target nativeview::runtime)
  endif()
  get_target_property(_rt_imported ${_rt_target} IMPORTED)
  get_target_property(_rt_type ${_rt_target} TYPE)
  if(NOT _rt_imported OR NOT (_rt_type STREQUAL "STATIC_LIBRARY" OR _rt_type STREQUAL "SHARED_LIBRARY"))
    message(FATAL_ERROR
      "Expected prebuilt nativeview::runtime to be an IMPORTED STATIC/SHARED library, "
      "got IMPORTED='${_rt_imported}', TYPE='${_rt_type}'"
    )
  endif()
endif()

add_executable(nv_cmake_consumer main.cpp)
set_target_properties(nv_cmake_consumer PROPERTIES
  CXX_STANDARD 20
  CXX_STANDARD_REQUIRED ON
  CXX_EXTENSIONS OFF
)
target_link_libraries(nv_cmake_consumer PRIVATE nativeview::host_cxx)
if(MSVC)
  target_compile_options(nv_cmake_consumer PRIVATE /W4 /WX /utf-8 /EHsc)
else()
  target_compile_options(nv_cmake_consumer PRIVATE -Wall -Wextra -Werror -pedantic)
endif()

enable_testing()
add_test(NAME nv_cmake_consumer_smoke COMMAND nv_cmake_consumer)
