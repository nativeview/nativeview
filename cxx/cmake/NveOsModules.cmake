# Shared CMake helper orchestrating the 7 Direct-First Hybrid FFI OS capability module leaves
# (`clipboard`, `filesystem`, `secure-store`, `linking`, `system-env`, `haptics`, `desktop-menu`)
# for native hosts (`macos-shell`, `gtk-shell`, `qt-shell`, `windows-shell`).
#
# Boundary invariant ([INV:module-and-host-boundaries]):
#   - Included ONLY by host shells (`hosts/*`), NEVER by `packages/core/*`.
#   - Every OS capability implementation lives in `packages/modules/<cap>/{apple,gtk,qt,windows}/`,
#     declared via `packages/modules/<cap>/CMakeLists.txt` (`cxx/cmake/NveModuleCxx.cmake`).
#   - Targets are named `nve::<snake>_{cxx,apple,gtk,qt,win}`.
#
# Usage (after `NveHostStack.cmake` and toolkit `find_package` / `pkg_check_modules`):
#   include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NveOsModules.cmake")
#   nve_add_apple_os_modules()                     # defines nve::*_apple and NVE_APPLE_OS_MODULE_TARGETS
#   nve_link_apple_os_modules(my_apple_host_lib)   # links nve::*_apple + applies nve_host_sanitize
#   nve_link_gtk_os_modules(my_gtk_host_lib)       # links nve::*_gtk (Apple clipboard on macOS) + sanitize
#   nve_link_qt_os_modules(my_qt_host_lib)         # links nve::*_qt (Apple/Win32 clipboard on macOS/Win) + sanitize
#   nve_link_windows_os_modules(my_win_host_lib)   # links nve::*_win   + applies nve_host_sanitize

include_guard(GLOBAL)

macro(_nve_enable_apple_objc_langs)
  if(APPLE)
    if(NOT DEFINED CMAKE_OBJC_COMPILER AND CMAKE_C_COMPILER)
      set(CMAKE_OBJC_COMPILER "${CMAKE_C_COMPILER}")
    endif()
    if(NOT DEFINED CMAKE_OBJCXX_COMPILER AND CMAKE_CXX_COMPILER)
      set(CMAKE_OBJCXX_COMPILER "${CMAKE_CXX_COMPILER}")
    endif()
    enable_language(OBJC)
    enable_language(OBJCXX)
  endif()
endmacro()

# Adds all 7 OS module subdirectories (idempotent).
function(nve_add_os_module_specs)
  get_filename_component(_repo_root "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/../.." ABSOLUTE)
  set(_caps clipboard filesystem secure-store linking system-env haptics desktop-menu)
  set(_snakes clipboard filesystem secure_store linking system_env haptics desktop_menu)
  list(LENGTH _caps _count)
  math(EXPR _last "${_count} - 1")
  foreach(_i RANGE 0 ${_last})
    list(GET _caps ${_i} _cap)
    list(GET _snakes ${_i} _snake)
    if(NOT TARGET nve_${_snake}_cxx)
      add_subdirectory(
        "${_repo_root}/packages/modules/${_cap}"
        "${CMAKE_BINARY_DIR}/nve_os_modules/${_cap}"
      )
    endif()
  endforeach()
endfunction()

function(nve_add_apple_os_modules)
  _nve_enable_apple_objc_langs()
  nve_add_os_module_specs()
  set(NVE_APPLE_OS_MODULE_TARGETS
    nve::clipboard_apple
    nve::filesystem_apple
    nve::secure_store_apple
    nve::linking_apple
    nve::system_env_apple
    nve::haptics_apple
    nve::desktop_menu_apple
    PARENT_SCOPE
  )
endfunction()

function(_nve_link_os_module_leaves target suffix)
  nve_add_os_module_specs()
  set(_snakes clipboard filesystem secure_store linking system_env haptics desktop_menu)
  set(_leaf_targets)
  foreach(_snake IN LISTS _snakes)
    set(_leaf_suffix "${suffix}")
    # Prefer canonical per-OS leaves over toolkit wrappers:
    # - clipboard: `apple` on macOS, `win` on Windows (Qt), toolkit leaf on Linux.
    # - filesystem: `apple` on macOS/iOS, `win` on Windows / windows-shell, toolkit leaf on Linux.
    # - haptics: `apple` on macOS/iOS, header-only `cxx` (`UnsupportedHapticsHost`) elsewhere.
    # - secure_store & linking: `apple` on macOS/iOS, `win` on Windows / windows-shell, `linux` on Linux.
    # - system_env: `apple` on macOS/iOS, `win` on Windows / windows-shell, toolkit+portal leaf on Linux.
    if(_snake STREQUAL "clipboard")
      if(APPLE AND (suffix STREQUAL "gtk" OR suffix STREQUAL "qt"))
        set(_leaf_suffix "apple")
      elseif(WIN32 AND suffix STREQUAL "qt")
        set(_leaf_suffix "win")
      endif()
    elseif(_snake STREQUAL "filesystem")
      if(suffix STREQUAL "win" OR (WIN32 AND suffix STREQUAL "qt"))
        set(_leaf_suffix "win")
      elseif(APPLE)
        set(_leaf_suffix "apple")
      endif()
    elseif(_snake STREQUAL "haptics")
      if(APPLE AND NOT suffix STREQUAL "win")
        set(_leaf_suffix "apple")
      else()
        set(_leaf_suffix "cxx")
      endif()
    elseif(_snake STREQUAL "secure_store" OR _snake STREQUAL "linking")
      if(suffix STREQUAL "win" OR (WIN32 AND suffix STREQUAL "qt"))
        set(_leaf_suffix "win")
      elseif(APPLE)
        set(_leaf_suffix "apple")
      else()
        set(_leaf_suffix "linux")
      endif()
    elseif(_snake STREQUAL "system_env")
      if(suffix STREQUAL "win" OR (WIN32 AND suffix STREQUAL "qt"))
        set(_leaf_suffix "win")
      elseif(APPLE)
        set(_leaf_suffix "apple")
      endif()
    endif()
    set(_raw "nve_${_snake}_${_leaf_suffix}")
    set(_alias "nve::${_snake}_${_leaf_suffix}")
    if(NOT TARGET ${_alias})
      message(FATAL_ERROR
        "NveOsModules.cmake: expected target '${_alias}' was not created. "
        "Ensure the platform toolkit package (OBJC/OBJCXX / GTK4 / Qt6::Widgets) is found before calling nve_link_${suffix}_os_modules()."
      )
    endif()
    target_link_libraries(${target} PUBLIC ${_alias})
    if(NOT _leaf_suffix STREQUAL "cxx")
      list(APPEND _leaf_targets ${_raw})
    endif()
  endforeach()
  if(COMMAND nve_host_sanitize AND _leaf_targets)
    nve_host_sanitize(${_leaf_targets})
  endif()
endfunction()

function(nve_link_apple_os_modules target)
  _nve_enable_apple_objc_langs()
  _nve_link_os_module_leaves(${target} apple)
endfunction()

function(nve_link_gtk_os_modules target)
  _nve_enable_apple_objc_langs()
  _nve_link_os_module_leaves(${target} gtk)
endfunction()

function(nve_link_qt_os_modules target)
  _nve_enable_apple_objc_langs()
  _nve_link_os_module_leaves(${target} qt)
endfunction()

function(nve_link_windows_os_modules target)
  _nve_link_os_module_leaves(${target} win)
endfunction()

# Builds a real `cdylib` app implementing `NVE_IFACE_SURFACE` + `NVE_IFACE_DIRECT_HOST` and
# defines `NVE_TEST_DIRECT_OS_APP_MODULE` on `test_target` for end-to-end host tests.
function(nve_use_direct_os_app_fixture test_target prefix)
  get_filename_component(_repo_root "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/../.." ABSOLUTE)
  nve_add_os_module_specs()
  set(_fx "${prefix}_direct_os_app")
  if(NOT TARGET ${_fx})
    add_library(${_fx} SHARED "${_repo_root}/cxx/tests/direct_os_app_fixture.cpp")
    target_compile_definitions(${_fx} PRIVATE NVE_BUILDING_LIBRARY=1)
    target_link_libraries(${_fx} PRIVATE
      nve::clipboard_cxx nve::filesystem_cxx nve::secure_store_cxx
      nve::linking_cxx nve::system_env_cxx nve::haptics_cxx)
    set_target_properties(${_fx} PROPERTIES
      CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF
      CXX_VISIBILITY_PRESET hidden)
  endif()
  target_compile_definitions(${test_target} PRIVATE NVE_TEST_DIRECT_OS_APP_MODULE="$<TARGET_FILE:${_fx}>")
  add_dependencies(${test_target} ${_fx})
endfunction()
