cmake_minimum_required(VERSION 3.24)
project(nve_camera_cxx LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

set(NVE_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../..")
include("${NVE_REPO_ROOT}/cxx/cmake/NveCodegen.cmake")
nve_ensure_abi_codegen()

if(NOT TARGET nve::host_cxx)
  add_subdirectory("${NVE_REPO_ROOT}/packages/core/host-cxx" "${CMAKE_CURRENT_BINARY_DIR}/nve_host_cxx")
endif()

add_library(nve_camera_cxx INTERFACE)
target_include_directories(nve_camera_cxx
  INTERFACE
    ${CMAKE_CURRENT_SOURCE_DIR}/include
)
target_link_libraries(nve_camera_cxx INTERFACE nve::host_cxx)

if(PROJECT_IS_TOP_LEVEL)
  enable_testing()
  set(_nve_cam_sanitize "")
  if(NOT MSVC)
    include(CheckCXXSourceCompiles)
    set(CMAKE_REQUIRED_FLAGS "-fsanitize=address,undefined")
    set(CMAKE_REQUIRED_LINK_OPTIONS "-fsanitize=address,undefined")
    check_cxx_source_compiles("int main() { return 0; }" NVE_CAMERA_HAS_SANITIZERS)
    unset(CMAKE_REQUIRED_FLAGS)
    unset(CMAKE_REQUIRED_LINK_OPTIONS)
    if(NVE_CAMERA_HAS_SANITIZERS)
      set(_nve_cam_sanitize -fsanitize=address,undefined -fno-sanitize-recover=all -fno-omit-frame-pointer)
    endif()
  endif()

  add_executable(nve_camera_test tests/camera_test.cpp)
  if(MSVC)
    target_compile_options(nve_camera_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX /DNOMINMAX /DWIN32_LEAN_AND_MEAN)
  else()
    target_compile_options(nve_camera_test PRIVATE -Wall -Wextra -Werror ${_nve_cam_sanitize})
    target_link_options(nve_camera_test PRIVATE ${_nve_cam_sanitize})
  endif()
  target_link_libraries(nve_camera_test PRIVATE nve_camera_cxx)
  add_test(NAME camera_test COMMAND nve_camera_test)

  add_executable(nve_camera_c11_wire_test tests/camera_c11_wire_test.c)
  set_target_properties(nve_camera_c11_wire_test PROPERTIES C_STANDARD 11 C_STANDARD_REQUIRED ON C_EXTENSIONS OFF)
  if(MSVC)
    target_compile_options(nve_camera_c11_wire_test PRIVATE /utf-8 /W4 /WX)
  else()
    target_compile_options(nve_camera_c11_wire_test PRIVATE -Wall -Wextra -Werror -pedantic -Wstrict-prototypes -Wconversion -Wsign-conversion -Wshadow ${_nve_cam_sanitize})
    target_link_options(nve_camera_c11_wire_test PRIVATE ${_nve_cam_sanitize})
  endif()
  target_link_libraries(nve_camera_c11_wire_test PRIVATE nve_camera_cxx)
  add_test(NAME camera_c11_wire_test COMMAND nve_camera_c11_wire_test)

  add_executable(nve_camera_win_logic_test
    ../windows/nve_camera_win_logic.c
    ../windows/tests/camera_win_logic_test.c
  )
  set_target_properties(nve_camera_win_logic_test PROPERTIES C_STANDARD 11 C_STANDARD_REQUIRED ON C_EXTENSIONS OFF)
  target_include_directories(nve_camera_win_logic_test PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/../windows/include")
  if(MSVC)
    target_compile_options(nve_camera_win_logic_test PRIVATE /utf-8 /W4 /WX)
  else()
    target_compile_options(nve_camera_win_logic_test PRIVATE -Wall -Wextra -Werror -pedantic -Wstrict-prototypes ${_nve_cam_sanitize})
    target_link_options(nve_camera_win_logic_test PRIVATE ${_nve_cam_sanitize})
  endif()
  target_link_libraries(nve_camera_win_logic_test PRIVATE nve_camera_cxx)
  if(UNIX AND NOT APPLE)
    target_link_libraries(nve_camera_win_logic_test PRIVATE m)
  endif()
  add_test(NAME camera_win_logic_test COMMAND nve_camera_win_logic_test)

  if(UNIX)
    set(_nve_cam_linux_dir "${CMAKE_CURRENT_SOURCE_DIR}/../linux")
    add_executable(nve_camera_linux_logic_test
      "${_nve_cam_linux_dir}/tests/camera_linux_logic_test.c"
      "${_nve_cam_linux_dir}/nve_camera_linux_logic.c"
      "${_nve_cam_linux_dir}/nve_camera_linux_policy.c"
      "${_nve_cam_linux_dir}/nve_camera_linux_discovery.c"
      "${_nve_cam_linux_dir}/nve_camera_linux_ops.c"
      "${_nve_cam_linux_dir}/nve_camera_linux_session.c"
      "${_nve_cam_linux_dir}/nve_camera_linux_frame.c"
      "${_nve_cam_linux_dir}/nve_camera_linux_controls.c"
      "${_nve_cam_linux_dir}/nve_camera_linux_portal.c"
      "${_nve_cam_linux_dir}/nve_camera_linux_pipewire_discovery.c"
      "${_nve_cam_linux_dir}/nve_camera_linux_pipewire.c"
      "${_nve_cam_linux_dir}/nve_camera_linux_v4l2.c"
      "${_nve_cam_linux_dir}/nve_camera_linux_v4l2_controls.c"
      "${_nve_cam_linux_dir}/nve_camera_linux_jpeg.c"
      "${_nve_cam_linux_dir}/nve_camera_linux_capture.c"
    )
    set_target_properties(nve_camera_linux_logic_test PROPERTIES
      C_STANDARD 11 C_STANDARD_REQUIRED ON C_EXTENSIONS OFF)
    target_include_directories(nve_camera_linux_logic_test PRIVATE
      "${_nve_cam_linux_dir}/include"
      "${_nve_cam_linux_dir}"
    )
    target_compile_options(nve_camera_linux_logic_test PRIVATE
      -Wall -Wextra -Werror -pedantic -Wstrict-prototypes -Wconversion -Wsign-conversion -Wshadow
      ${_nve_cam_sanitize})
    target_link_options(nve_camera_linux_logic_test PRIVATE ${_nve_cam_sanitize})
    target_link_libraries(nve_camera_linux_logic_test PRIVATE nve_camera_cxx pthread m)
    add_test(NAME camera_linux_logic_test COMMAND nve_camera_linux_logic_test)
  endif()
endif()
