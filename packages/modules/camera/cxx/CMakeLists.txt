cmake_minimum_required(VERSION 3.24)
project(nv_camera_cxx LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

set(NV_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../..")
include("${NV_REPO_ROOT}/cxx/cmake/NvCodegen.cmake")
nv_ensure_abi_codegen()

if(NOT TARGET nv::host_cxx)
  add_subdirectory("${NV_REPO_ROOT}/packages/core/host-cxx" "${CMAKE_CURRENT_BINARY_DIR}/nv_host_cxx")
endif()

add_library(nv_camera_cxx INTERFACE)
target_include_directories(nv_camera_cxx
  INTERFACE
    ${CMAKE_CURRENT_SOURCE_DIR}/include
)
target_link_libraries(nv_camera_cxx INTERFACE nv::host_cxx)

if(PROJECT_IS_TOP_LEVEL)
  enable_testing()
  set(_nv_cam_sanitize "")
  if(NOT MSVC)
    include(CheckCXXSourceCompiles)
    set(CMAKE_REQUIRED_FLAGS "-fsanitize=address,undefined")
    set(CMAKE_REQUIRED_LINK_OPTIONS "-fsanitize=address,undefined")
    check_cxx_source_compiles("int main() { return 0; }" NV_CAMERA_HAS_SANITIZERS)
    unset(CMAKE_REQUIRED_FLAGS)
    unset(CMAKE_REQUIRED_LINK_OPTIONS)
    if(NV_CAMERA_HAS_SANITIZERS)
      set(_nv_cam_sanitize -fsanitize=address,undefined -fno-sanitize-recover=all -fno-omit-frame-pointer)
    endif()
  endif()

  add_executable(nv_camera_test tests/abi.cpp)
  if(MSVC)
    target_compile_options(nv_camera_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX /DNOMINMAX /DWIN32_LEAN_AND_MEAN)
  else()
    target_compile_options(nv_camera_test PRIVATE -Wall -Wextra -Werror ${_nv_cam_sanitize})
    target_link_options(nv_camera_test PRIVATE ${_nv_cam_sanitize})
  endif()
  target_link_libraries(nv_camera_test PRIVATE nv_camera_cxx)
  add_test(NAME camera_test COMMAND nv_camera_test)

  add_executable(nv_camera_client_test tests/client.cpp)
  if(MSVC)
    target_compile_options(nv_camera_client_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX /DNOMINMAX /DWIN32_LEAN_AND_MEAN)
  else()
    target_compile_options(nv_camera_client_test PRIVATE -Wall -Wextra -Werror ${_nv_cam_sanitize})
    target_link_options(nv_camera_client_test PRIVATE ${_nv_cam_sanitize})
  endif()
  target_link_libraries(nv_camera_client_test PRIVATE nv_camera_cxx)
  add_test(NAME camera_client_test COMMAND nv_camera_client_test)

  add_executable(nv_camera_c11_wire_test tests/c11_wire.c)
  set_target_properties(nv_camera_c11_wire_test PROPERTIES C_STANDARD 11 C_STANDARD_REQUIRED ON C_EXTENSIONS OFF)
  if(MSVC)
    target_compile_options(nv_camera_c11_wire_test PRIVATE /utf-8 /W4 /WX)
  else()
    target_compile_options(nv_camera_c11_wire_test PRIVATE -Wall -Wextra -Werror -pedantic -Wstrict-prototypes -Wconversion -Wsign-conversion -Wshadow ${_nv_cam_sanitize})
    target_link_options(nv_camera_c11_wire_test PRIVATE ${_nv_cam_sanitize})
  endif()
  target_link_libraries(nv_camera_c11_wire_test PRIVATE nv_camera_cxx)
  add_test(NAME camera_c11_wire_test COMMAND nv_camera_c11_wire_test)

  add_executable(nv_camera_win_logic_test
    ../windows/logic.c
    ../windows/tests/logic.c
  )
  set_target_properties(nv_camera_win_logic_test PROPERTIES C_STANDARD 11 C_STANDARD_REQUIRED ON C_EXTENSIONS OFF)
  target_include_directories(nv_camera_win_logic_test PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/../windows/include")
  if(MSVC)
    # The test counts allocations with C11 atomics.
    target_compile_options(nv_camera_win_logic_test PRIVATE /utf-8 /W4 /WX /experimental:c11atomics)
  else()
    target_compile_options(nv_camera_win_logic_test PRIVATE -Wall -Wextra -Werror -pedantic -Wstrict-prototypes ${_nv_cam_sanitize})
    target_link_options(nv_camera_win_logic_test PRIVATE ${_nv_cam_sanitize})
  endif()
  target_link_libraries(nv_camera_win_logic_test PRIVATE nv_camera_cxx)
  if(UNIX AND NOT APPLE)
    target_link_libraries(nv_camera_win_logic_test PRIVATE m)
  endif()
  add_test(NAME camera_win_logic_test COMMAND nv_camera_win_logic_test)

  if(UNIX)
    set(_nv_cam_linux_dir "${CMAKE_CURRENT_SOURCE_DIR}/../linux")
    set(_nv_cam_linux_sources
      "${_nv_cam_linux_dir}/logic.c"
      "${_nv_cam_linux_dir}/policy.c"
      "${_nv_cam_linux_dir}/discovery.c"
      "${_nv_cam_linux_dir}/ops.c"
      "${_nv_cam_linux_dir}/session.c"
      "${_nv_cam_linux_dir}/frame.c"
      "${_nv_cam_linux_dir}/controls.c"
      "${_nv_cam_linux_dir}/portal.c"
      "${_nv_cam_linux_dir}/pipewire_discovery.c"
      "${_nv_cam_linux_dir}/pipewire.c"
      "${_nv_cam_linux_dir}/v4l2.c"
      "${_nv_cam_linux_dir}/v4l2_controls.c"
      "${_nv_cam_linux_dir}/jpeg.c"
      "${_nv_cam_linux_dir}/capture.c"
    )
    add_executable(nv_camera_linux_logic_test
      "${_nv_cam_linux_dir}/tests/logic.c"
      ${_nv_cam_linux_sources}
    )
    set_target_properties(nv_camera_linux_logic_test PROPERTIES
      C_STANDARD 11 C_STANDARD_REQUIRED ON C_EXTENSIONS OFF)
    target_include_directories(nv_camera_linux_logic_test PRIVATE "${_nv_cam_linux_dir}/include")
    target_compile_options(nv_camera_linux_logic_test PRIVATE
      -Wall -Wextra -Werror -pedantic -Wstrict-prototypes -Wconversion -Wsign-conversion -Wshadow
      ${_nv_cam_sanitize})
    target_link_options(nv_camera_linux_logic_test PRIVATE ${_nv_cam_sanitize})
    target_link_libraries(nv_camera_linux_logic_test PRIVATE nv_camera_cxx pthread m)
    add_test(NAME camera_linux_logic_test COMMAND nv_camera_linux_logic_test)

    add_executable(nv_camera_linux_zero_copy_test
      "${_nv_cam_linux_dir}/tests/zero_copy.c"
      ${_nv_cam_linux_sources}
    )
    set_target_properties(nv_camera_linux_zero_copy_test PROPERTIES
      C_STANDARD 11 C_STANDARD_REQUIRED ON C_EXTENSIONS OFF)
    target_include_directories(nv_camera_linux_zero_copy_test PRIVATE "${_nv_cam_linux_dir}/include")
    target_compile_options(nv_camera_linux_zero_copy_test PRIVATE
      -Wall -Wextra -Werror -pedantic -Wstrict-prototypes -Wconversion -Wsign-conversion -Wshadow
      ${_nv_cam_sanitize})
    target_link_options(nv_camera_linux_zero_copy_test PRIVATE ${_nv_cam_sanitize})
    target_link_libraries(nv_camera_linux_zero_copy_test PRIVATE nv_camera_cxx pthread m)
    add_test(NAME camera_linux_zero_copy_test COMMAND nv_camera_linux_zero_copy_test)
  endif()
endif()
