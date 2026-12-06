# The native C++ host stack every desktop / ObjC++ shell links:
#   nv::host_cxx    header-only scene readers, `HostSession`, `RetainedTree`, `Nv02Writer`
#   nv::runtime     `libnv_runtime` (`nv_runtime_get_interface`)
#   nv::canvas_cxx  `nv.canvas` table binding + flat `nv.res.draw_list` codec
#   nv::svg_cxx     `nv.svg` table binding + `nv.res.svg_picture` native path driver
# plus, for host test suites, `nv::host_test_support` (`nv/host/testing/scripted_app.hpp`),
# `nv_add_app_module_fixtures(prefix)` / `nv_use_app_module_fixtures(target prefix)`, and
# `nv_host_sanitize(<targets>)` (ASan + UBSan when `NV_HOST_SANITIZE` is on: by default for
# Debug / untyped builds with a supporting toolchain).
#
#   include("${NV_ROOT}/cxx/cmake/NvHostStack.cmake")
#   target_link_libraries(my_host PRIVATE nv::host_cxx nv::runtime nv::canvas_cxx)

include_guard(GLOBAL)

get_filename_component(_nv_stack_root "${CMAKE_CURRENT_LIST_DIR}/../.." ABSOLUTE)

include("${CMAKE_CURRENT_LIST_DIR}/NvRuntime.cmake")
include("${CMAKE_CURRENT_LIST_DIR}/NvHostFixtures.cmake")

if(NOT TARGET nv_host_cxx)
  add_subdirectory("${_nv_stack_root}/packages/core/host-cxx" "${CMAKE_BINARY_DIR}/nv_host_cxx")
endif()
if(NOT TARGET nv_host_test_support)
  add_library(nv_host_test_support INTERFACE)
  add_library(nv::host_test_support ALIAS nv_host_test_support)
  target_include_directories(nv_host_test_support INTERFACE "${_nv_stack_root}/packages/core/host-cxx/tests/support/include")
  target_link_libraries(nv_host_test_support INTERFACE nv_host_cxx)
endif()
if((CMAKE_BUILD_TYPE STREQUAL "" OR CMAKE_BUILD_TYPE STREQUAL "Debug") AND NOT IOS)
  set(_nv_sanitize_default ON)
else()
  set(_nv_sanitize_default OFF)
endif()
option(NV_HOST_SANITIZE "Build host shells and their tests with ASan + UBSan" ${_nv_sanitize_default})

function(nv_host_sanitize)
  if(NOT NV_HOST_SANITIZE OR MSVC)
    return()
  endif()
  if(NOT DEFINED NV_HOST_HAS_SANITIZERS)
    include(CheckCXXSourceCompiles)
    set(CMAKE_REQUIRED_FLAGS "-fsanitize=address,undefined")
    set(CMAKE_REQUIRED_LINK_OPTIONS "-fsanitize=address,undefined")
    check_cxx_source_compiles("int main() { return 0; }" NV_HOST_HAS_SANITIZERS)
  endif()
  if(NOT NV_HOST_HAS_SANITIZERS)
    return()
  endif()
  foreach(_target IN LISTS ARGN)
    target_compile_options(${_target} PRIVATE
      -fsanitize=address,undefined -fno-sanitize-recover=all -fno-omit-frame-pointer)
    target_link_options(${_target} PRIVATE -fsanitize=address,undefined)
  endforeach()
endfunction()

if(NOT TARGET nv_canvas_cxx AND EXISTS "${_nv_stack_root}/packages/modules/canvas/cxx/CMakeLists.txt")
  add_subdirectory("${_nv_stack_root}/packages/modules/canvas/cxx" "${CMAKE_BINARY_DIR}/nv_canvas_cxx")
endif()
if(NOT TARGET nv_svg_cxx AND EXISTS "${_nv_stack_root}/packages/modules/svg/cxx/CMakeLists.txt")
  add_subdirectory("${_nv_stack_root}/packages/modules/svg/cxx" "${CMAKE_BINARY_DIR}/nv_svg_cxx")
endif()
