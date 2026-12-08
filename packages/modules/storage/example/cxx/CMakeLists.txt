cmake_minimum_required(VERSION 3.20)
project(nv_storage_cxx_showcase LANGUAGES C CXX)

set(NV_HOST_CXX_BUILD_TESTS OFF CACHE BOOL "" FORCE)
add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../../../core/host-cxx"
  "${CMAKE_CURRENT_BINARY_DIR}/host-cxx"
)

find_program(CARGO_EXECUTABLE cargo REQUIRED)

set(NV_STORAGE_FFI_MANIFEST "${CMAKE_CURRENT_SOURCE_DIR}/ffi/Cargo.toml")
set(NV_STORAGE_FFI_TARGET_DIR "${CMAKE_CURRENT_BINARY_DIR}/cargo-target")
set(NV_STORAGE_FFI_LIB_DIR "${NV_STORAGE_FFI_TARGET_DIR}/debug")

if(APPLE)
  set(NV_STORAGE_FFI_LIB "${NV_STORAGE_FFI_LIB_DIR}/libnv_storage_cxx_example.dylib")
elseif(WIN32)
  set(NV_STORAGE_FFI_LIB "${NV_STORAGE_FFI_LIB_DIR}/nv_storage_cxx_example.dll.lib")
  set(NV_STORAGE_FFI_DLL "${NV_STORAGE_FFI_LIB_DIR}/nv_storage_cxx_example.dll")
else()
  set(NV_STORAGE_FFI_LIB "${NV_STORAGE_FFI_LIB_DIR}/libnv_storage_cxx_example.so")
endif()

set(NV_STORAGE_FFI_BYPRODUCTS "")
if(WIN32)
  set(NV_STORAGE_FFI_BYPRODUCTS BYPRODUCTS "${NV_STORAGE_FFI_DLL}")
endif()

add_custom_command(
  OUTPUT "${NV_STORAGE_FFI_LIB}"
  ${NV_STORAGE_FFI_BYPRODUCTS}
  COMMAND ${CMAKE_COMMAND} -E env
    "CARGO_TARGET_DIR=${NV_STORAGE_FFI_TARGET_DIR}"
    "${CARGO_EXECUTABLE}" build --manifest-path "${NV_STORAGE_FFI_MANIFEST}"
  DEPENDS
    "${NV_STORAGE_FFI_MANIFEST}"
    "${CMAKE_CURRENT_SOURCE_DIR}/ffi/src/lib.rs"
  COMMENT "Building Direct-FFI cdylib for nativeview-storage C++20 showcase"
)

add_custom_target(nv_storage_ffi_build DEPENDS "${NV_STORAGE_FFI_LIB}")

add_library(nv_storage_ffi SHARED IMPORTED GLOBAL)
add_dependencies(nv_storage_ffi nv_storage_ffi_build)
if(WIN32)
  set_target_properties(nv_storage_ffi PROPERTIES
    IMPORTED_IMPLIB "${NV_STORAGE_FFI_LIB}"
    IMPORTED_LOCATION "${NV_STORAGE_FFI_DLL}"
  )
else()
  set_target_properties(nv_storage_ffi PROPERTIES
    IMPORTED_LOCATION "${NV_STORAGE_FFI_LIB}"
  )
endif()

add_executable(storage_cxx_showcase main.cpp)
set_target_properties(storage_cxx_showcase PROPERTIES
  CXX_STANDARD 20
  CXX_STANDARD_REQUIRED ON
  CXX_EXTENSIONS OFF
  BUILD_RPATH "${NV_STORAGE_FFI_LIB_DIR}"
)

target_include_directories(storage_cxx_showcase PRIVATE
  "${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/include"
)

target_link_libraries(storage_cxx_showcase PRIVATE
  nv_host_cxx
  nv_storage_ffi
)

if(WIN32)
  add_custom_command(TARGET storage_cxx_showcase POST_BUILD
    COMMAND ${CMAKE_COMMAND} -E copy_if_different
      "$<TARGET_FILE:nv_storage_ffi>"
      "$<TARGET_FILE_DIR:storage_cxx_showcase>"
    COMMENT "Copying Direct-FFI DLL beside storage_cxx_showcase"
  )
endif()

if(MSVC)
  target_compile_options(storage_cxx_showcase PRIVATE /W4 /WX /utf-8 /EHsc)
else()
  target_compile_options(storage_cxx_showcase PRIVATE
    -Wall -Wextra -Werror -pedantic -Wconversion -Wsign-conversion -Wshadow
  )
endif()

enable_testing()
add_test(
  NAME storage_cxx_self_test_memory
  COMMAND storage_cxx_showcase --self-test
)
add_test(
  NAME storage_cxx_self_test_memory_ignores_env
  COMMAND storage_cxx_showcase --self-test
)
set_tests_properties(storage_cxx_self_test_memory_ignores_env PROPERTIES
  ENVIRONMENT "NV_STORAGE_DATA_DIR=${CMAKE_CURRENT_BINARY_DIR}/unused-inherited-env-dir"
)
add_test(
  NAME storage_cxx_self_test_wal
  COMMAND storage_cxx_showcase --self-test --data-dir "${CMAKE_CURRENT_BINARY_DIR}/wal-test-dir"
)
