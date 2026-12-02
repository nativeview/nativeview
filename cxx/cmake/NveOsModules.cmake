# Shared CMake helper orchestrating the 7 Direct-First Hybrid FFI OS capability module leaves
# (`clipboard`, `filesystem`, `secure-store`, `linking`, `system-env`, `haptics`, `desktop-menu`)
# for native hosts (`macos-shell`, `gtk-shell`, `qt-shell`, `windows-shell`).
#
# Boundary & single-source invariants ([INV:module-and-host-boundaries], [INV:os-module-single-source]):
#   - Included ONLY by host shells (`hosts/*`), NEVER by `packages/core/*`.
#   - Routing is OS-first (`APPLE -> _apple`, `WIN32 -> _win`, `LINUX -> _linux` for Pure-OS modules;
#     header-only `_cxx` for `haptics` on non-Apple; toolkit `_{gtk,qt}` strictly for explicitly
#     documented Linux display-server-coupled exceptions and GTK/Qt window-attached menu bars).
#   - Targets are named `nve::<snake>_{cxx,apple,win,linux,gtk,qt}`.
#
# Usage (after `NveHostStack.cmake` and toolkit `find_package` / `pkg_check_modules`):
#   include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NveOsModules.cmake")
#   nve_add_apple_os_modules()                     # defines nve::*_apple and NVE_APPLE_OS_MODULE_TARGETS
#   nve_link_apple_os_modules(my_apple_host_lib)   # links OS-first Apple leaves + nve_host_sanitize
#   nve_link_gtk_os_modules(my_gtk_host_lib)       # links OS-first leaves (Linux GTK4 exceptions) + sanitize
#   nve_link_qt_os_modules(my_qt_host_lib)         # links OS-first leaves (Linux Qt6 exceptions) + sanitize
#   nve_link_windows_os_modules(my_win_host_lib)   # links OS-first Win32 leaves + nve_host_sanitize

include_guard(GLOBAL)

option(NVE_ENABLE_CAMERA "Enable opt-in native camera Direct-FFI module" OFF)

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

# Adds all OS module subdirectories (7 core + opt-in `webview`, idempotent).
function(nve_add_os_module_specs)
  get_filename_component(_repo_root "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/../.." ABSOLUTE)
  set(_caps clipboard filesystem secure-store linking system-env haptics desktop-menu webview app-scene)
  set(_snakes clipboard filesystem secure_store linking system_env haptics desktop_menu webview app_scene)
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
  get_filename_component(_repo_root "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/../.." ABSOLUTE)
  if(NOT TARGET nve_camera_apple_core)
    add_subdirectory(
      "${_repo_root}/packages/modules/camera"
      "${CMAKE_BINARY_DIR}/nve_os_modules/camera"
    )
  endif()
  set(NVE_APPLE_OS_MODULE_TARGETS
    nve::clipboard_apple
    nve::filesystem_apple
    nve::secure_store_apple
    nve::linking_apple
    nve::system_env_apple
    nve::haptics_apple
    nve::desktop_menu_apple
    nve::app_scene_apple
    PARENT_SCOPE
  )
endfunction()

# Declarative OS-first leaf resolver for a single OS capability module.
#
# Categories:
#   1. Pure-OS (`secure_store`, `linking`): always `_apple` / `_win` / `_linux`.
#   2. Apple-only native + header-only fallback (`haptics`): `_apple` on Apple, `_cxx` elsewhere.
#   3. Linux display-server-coupled exceptions (`clipboard`, `filesystem`, `system_env`):
#      `_apple` on Apple, `_win` on Windows, toolkit (`_gtk` / `_qt`) on Linux.
#   4. Window-attached menu-bar toolkit exception (`desktop_menu`):
#      `_gtk` / `_qt` when hosted inside GTK4 / Qt6 windows, else `_apple` / `_win` / `_linux`.
function(nve_resolve_os_module_leaf_suffix out_var snake host_suffix)
  # Effective target OS: explicit `win` hosts (including portable macOS/Linux builds of
  # `hosts/windows-shell`) always target Windows leaves; otherwise route by host OS.
  if(host_suffix STREQUAL "win" OR WIN32)
    set(_target_os "win")
  elseif(APPLE)
    set(_target_os "apple")
  else()
    set(_target_os "linux")
  endif()

  set(_pure_os_modules secure_store linking)
  set(_header_fallback_non_apple_modules haptics webview)
  set(_linux_toolkit_exceptions clipboard filesystem system_env)
  set(_window_toolkit_exceptions desktop_menu)

  if(snake IN_LIST _pure_os_modules)
    set(_resolved "${_target_os}")
  elseif(snake IN_LIST _header_fallback_non_apple_modules)
    if(_target_os STREQUAL "apple")
      set(_resolved "apple")
    else()
      set(_resolved "cxx")
    endif()
  elseif(snake IN_LIST _linux_toolkit_exceptions)
    if(_target_os STREQUAL "linux" AND (host_suffix STREQUAL "gtk" OR host_suffix STREQUAL "qt"))
      set(_resolved "${host_suffix}")
    else()
      set(_resolved "${_target_os}")
    endif()
  elseif(snake IN_LIST _window_toolkit_exceptions)
    if(host_suffix STREQUAL "gtk")
      set(_resolved "gtk")
    elseif(host_suffix STREQUAL "qt" AND _target_os STREQUAL "linux")
      set(_resolved "qt")
    else()
      set(_resolved "${_target_os}")
    endif()
  else()
    set(_resolved "${_target_os}")
  endif()

  set(${out_var} "${_resolved}" PARENT_SCOPE)
endfunction()

function(_nve_link_os_module_leaves target suffix)
  nve_add_os_module_specs()
  set(_snakes clipboard filesystem secure_store linking system_env haptics desktop_menu)
  set(_leaf_targets)
  foreach(_snake IN LISTS _snakes)
    nve_resolve_os_module_leaf_suffix(_leaf_suffix "${_snake}" "${suffix}")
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

function(nve_link_camera_os_module target)
  get_filename_component(_repo_root "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/../.." ABSOLUTE)
  if(NOT TARGET nve_camera_cxx)
    add_subdirectory(
      "${_repo_root}/packages/modules/camera"
      "${CMAKE_BINARY_DIR}/nve_os_modules/camera"
    )
  endif()
  if(APPLE AND TARGET nve::camera_apple_core)
    target_link_libraries(${target} PUBLIC nve::camera_apple_core)
    target_compile_definitions(${target} PUBLIC NVE_ENABLE_CAMERA=1)
    if(COMMAND nve_host_sanitize)
      nve_host_sanitize(nve_camera_apple_core)
    endif()
  elseif(UNIX AND NOT APPLE AND TARGET nve::camera_linux_core)
    target_link_libraries(${target} PUBLIC nve::camera_linux_core)
    target_compile_definitions(${target} PUBLIC NVE_ENABLE_CAMERA=1)
    if(COMMAND nve_host_sanitize)
      nve_host_sanitize(nve_camera_linux_core)
    endif()
  endif()
endfunction()

function(nve_link_gtk_os_modules target)
  _nve_enable_apple_objc_langs()
  _nve_link_os_module_leaves(${target} gtk)
  if(NVE_ENABLE_CAMERA)
    nve_link_camera_os_module(${target})
  endif()
endfunction()

function(nve_link_qt_os_modules target)
  _nve_enable_apple_objc_langs()
  _nve_link_os_module_leaves(${target} qt)
  if(NVE_ENABLE_CAMERA)
    nve_link_camera_os_module(${target})
  endif()
endfunction()

function(nve_link_windows_os_modules target)
  _nve_link_os_module_leaves(${target} win)
endfunction()

# Links the `app-scene` Direct-FFI leaf (`nve::app_scene_{win,gtk,qt,linux}`) onto a host target.
function(nve_link_app_scene_module target leaf_suffix)
  get_filename_component(_repo_root "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/../.." ABSOLUTE)
  if(NOT TARGET nve_app_scene_cxx)
    add_subdirectory(
      "${_repo_root}/packages/modules/app-scene"
      "${CMAKE_BINARY_DIR}/nve_os_modules/app-scene"
    )
  endif()
  set(_raw "nve_app_scene_${leaf_suffix}")
  set(_alias "nve::app_scene_${leaf_suffix}")
  if(NOT TARGET ${_alias})
    message(FATAL_ERROR "NveOsModules.cmake: expected target '${_alias}' was not created.")
  endif()
  target_link_libraries(${target} PUBLIC ${_alias})
  if(COMMAND nve_host_sanitize)
    nve_host_sanitize(${_raw})
    if(TARGET nve_app_scene_linux AND (leaf_suffix STREQUAL "gtk" OR leaf_suffix STREQUAL "qt"))
      nve_host_sanitize(nve_app_scene_linux)
    endif()
  endif()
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
