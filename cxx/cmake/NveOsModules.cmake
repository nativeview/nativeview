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

set(NVE_MODULES "" CACHE STRING "Semicolon-separated optional NVE modules to link into host shells (e.g. camera;blur;video;webview)")

# Normalizes a semicolon- or comma-separated module list into unique lowercase tokens.
function(nve_normalize_modules out_var raw_list)
  string(REPLACE "," ";" _items "${raw_list}")
  set(_out)
  foreach(_item IN LISTS _items)
    string(STRIP "${_item}" _tok)
    string(TOLOWER "${_tok}" _tok)
    if(NOT _tok STREQUAL "" AND NOT _tok IN_LIST _out)
      list(APPEND _out "${_tok}")
    endif()
  endforeach()
  set(${out_var} "${_out}" PARENT_SCOPE)
endfunction()

function(nve_module_enabled out_var mod_name)
  nve_normalize_modules(_mods "${NVE_MODULES}")
  string(TOLOWER "${mod_name}" _needle)
  if(_needle IN_LIST _mods)
    set(${out_var} TRUE PARENT_SCOPE)
  else()
    set(${out_var} FALSE PARENT_SCOPE)
  endif()
endfunction()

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
  set(_apple_os_targets
    nve::clipboard_apple
    nve::filesystem_apple
    nve::secure_store_apple
    nve::linking_apple
    nve::system_env_apple
    nve::haptics_apple
    nve::app_scene_apple
  )
  if(NOT IOS)
    list(APPEND _apple_os_targets nve::desktop_menu_apple)
  endif()
  set(NVE_APPLE_OS_MODULE_TARGETS ${_apple_os_targets} PARENT_SCOPE)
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

# Ensures an optional Apple module subdirectory is added once and sanitized if `nve_host_sanitize` exists.
function(_nve_ensure_apple_opt_module rel_dir target_alias)
  get_filename_component(_repo_root "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/../.." ABSOLUTE)
  string(REPLACE "/" "_" _bin_name "${rel_dir}")
  if(NOT TARGET ${target_alias})
    add_subdirectory("${_repo_root}/packages/modules/${rel_dir}" "${CMAKE_BINARY_DIR}/nve_opt_modules/${_bin_name}")
    if(COMMAND nve_host_sanitize)
      foreach(_raw IN LISTS ARGN)
        if(TARGET ${_raw})
          nve_host_sanitize(${_raw})
        endif()
      endforeach()
    endif()
  endif()
endfunction()

# Registers all optional Apple module targets (used by `macos-shell` test targets that exercise
# every optional plugin without forcing them onto the default `nve_macos_shell` binary).
function(nve_add_apple_optional_modules)
  _nve_ensure_apple_opt_module("blur/apple" nve::blur_apple nve_blur_apple)
  _nve_ensure_apple_opt_module("video/apple" nve::video_view_apple nve_video_apple nve_video_view_apple)
  _nve_ensure_apple_opt_module("webview/apple" nve::webview_view_apple nve_webview_apple nve_webview_view_apple)
  _nve_ensure_apple_opt_module("camera/apple" nve::camera_apple nve_camera_apple_core nve_camera_apple)
endfunction()

# Links the platform-supported subset of optional NVE modules (from `${NVE_MODULES}` or an
# explicit `EXPLICIT_MODULES MODULES <list>` override) onto `TARGET` and generates
# `nve_host_modules.generated.h` inside the build directory so host code needs zero
# `#if defined(NVE_ENABLE_*)` ladders.
function(nve_configure_host_modules)
  cmake_parse_arguments(PARSE_ARGV 0 _arg "EXPLICIT_MODULES" "TARGET;HOST;SCOPE;OUTPUT_DIR" "MODULES")
  if(_arg_UNPARSED_ARGUMENTS)
    message(FATAL_ERROR "nve_configure_host_modules: unparsed arguments: ${_arg_UNPARSED_ARGUMENTS}")
  endif()
  if(NOT _arg_TARGET OR NOT _arg_HOST)
    message(FATAL_ERROR "nve_configure_host_modules: TARGET and HOST are required")
  endif()
  if(NOT _arg_SCOPE)
    set(_arg_SCOPE PRIVATE)
  endif()
  if(NOT _arg_OUTPUT_DIR)
    set(_arg_OUTPUT_DIR "${CMAKE_CURRENT_BINARY_DIR}/generated/${_arg_TARGET}")
  endif()
  if(_arg_EXPLICIT_MODULES)
    set(_raw_mods "${_arg_MODULES}")
  else()
    set(_raw_mods "${NVE_MODULES}")
  endif()

  nve_normalize_modules(_mods "${_raw_mods}")
  set(_known_modules camera blur video webview)
  foreach(_m IN LISTS _mods)
    if(NOT _m IN_LIST _known_modules)
      message(FATAL_ERROR
        "nve_configure_host_modules: unknown module '${_m}' (known modules: camera;blur;video;webview)"
      )
    endif()
  endforeach()

  get_filename_component(_repo_root "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/../.." ABSOLUTE)
  set(_modules_dir "${_repo_root}/packages/modules")

  set(_nve_mod_camera 0)
  set(_nve_mod_blur 0)
  set(_nve_mod_video 0)
  set(_nve_mod_webview 0)
  set(_includes "")
  set(_objc_includes "")
  set(_members "")
  set(_set_sink_body "")
  set(_reg_body "")
  set(_activate_body "")
  set(_unreg_body "")
  set(_camera_accessor "  [[nodiscard]] void* camera_core() noexcept { return nullptr; }")
  set(_view_plugins_fn "")

  if(_arg_HOST STREQUAL "macos" OR _arg_HOST STREQUAL "ios")
    if("blur" IN_LIST _mods)
      _nve_ensure_apple_opt_module("blur/apple" nve::blur_apple nve_blur_apple)
      target_link_libraries(${_arg_TARGET} ${_arg_SCOPE} nve::blur_apple)
      set(_nve_mod_blur 1)
      string(APPEND _objc_includes "#import \"NveAppleBlurSurfaceView.h\"\n")
    endif()
    if("video" IN_LIST _mods)
      _nve_ensure_apple_opt_module("video/apple" nve::video_view_apple nve_video_apple nve_video_view_apple)
      target_link_libraries(${_arg_TARGET} ${_arg_SCOPE} nve::video_view_apple)
      set(_nve_mod_video 1)
      string(APPEND _includes "#include \"NveVideoApple.h\"\n")
      string(APPEND _objc_includes "#import \"NveAppleVideoPlayerView.h\"\n")
      string(APPEND _members "  nve::video::apple::AppleVideoHost video_;\n  nve::hybrid::VideoHostRegistration video_reg_{video_};\n")
      string(APPEND _reg_body "    rc = video_reg_.register_with(reg, unreg, wire);\n    if (rc < 0) return rc;\n")
      string(APPEND _activate_body "    video_.setEventSink(sink);\n")
      string(APPEND _unreg_body "    video_.setEventSink(NveDirectEventSink{nullptr, nullptr});\n    video_reg_.unregister();\n")
    endif()
    if("webview" IN_LIST _mods)
      _nve_ensure_apple_opt_module("webview/apple" nve::webview_view_apple nve_webview_apple nve_webview_view_apple)
      target_link_libraries(${_arg_TARGET} ${_arg_SCOPE} nve::webview_view_apple)
      set(_nve_mod_webview 1)
      string(APPEND _includes "#include \"NveWebViewApple.h\"\n")
      string(APPEND _objc_includes "#import \"NveAppleWebView.h\"\n")
      string(APPEND _members "  nve::webview::apple::AppleWebViewHost webview_;\n  nve::hybrid::WebViewHostRegistration webview_reg_{webview_};\n")
      string(APPEND _reg_body "    rc = webview_reg_.register_with(reg, unreg, wire);\n    if (rc < 0) return rc;\n")
      string(APPEND _activate_body "    webview_.setEventSink(sink);\n")
      string(APPEND _unreg_body "    webview_.setEventSink(NveDirectEventSink{nullptr, nullptr});\n    webview_reg_.unregister();\n")
    endif()
    if("camera" IN_LIST _mods)
      _nve_ensure_apple_opt_module("camera/apple" nve::camera_apple nve_camera_apple_core nve_camera_apple)
      target_link_libraries(${_arg_TARGET} ${_arg_SCOPE} nve::camera_apple)
      set(_nve_mod_camera 1)
      string(APPEND _includes "#include \"NveAppleCameraHost.hpp\"\n")
      string(APPEND _objc_includes "#import \"NveAppleCamera.h\"\n")
      string(APPEND _members "  nve::camera::apple::AppleCameraRegistration camera_reg_;\n")
      string(APPEND _set_sink_body "    camera_reg_.setEventSink(sink);\n")
      string(APPEND _reg_body "    rc = camera_reg_.registerWith(reg, unreg, wire);\n    if (rc < 0) return rc;\n")
      string(APPEND _unreg_body "    camera_reg_.unregister();\n")
      set(_camera_accessor "  [[nodiscard]] NveCameraAppleCore* camera_core() noexcept { return camera_reg_.core(); }")
    endif()

    if(NOT _objc_includes STREQUAL "")
      string(APPEND _includes "#ifdef __OBJC__\n${_objc_includes}#endif\n")
    endif()

    set(_vp_body "  (void)root_view;\n  (void)mods;\n")
    if(_nve_mod_blur)
      string(APPEND _vp_body "  [root_view registerTablePlugin:nve::blur::apple::make_blur_table_plugin()];\n")
    endif()
    if(_nve_mod_video)
      string(APPEND _vp_body "  [root_view registerTablePlugin:nve::video::apple::make_video_table_plugin()];\n")
    endif()
    if(_nve_mod_webview)
      string(APPEND _vp_body "  [root_view registerTablePlugin:nve::webview::apple::make_webview_table_plugin()];\n")
    endif()
    if(_nve_mod_camera)
      string(APPEND _vp_body "  [root_view registerTablePlugin:nve::apple::make_camera_table_plugin(mods ? mods->camera_core() : nullptr)];\n")
    endif()
    set(_view_plugins_fn "\n#ifdef __OBJC__\ntemplate <class View>\ninline void register_view_plugins(View* root_view, OptionalDirectModules* mods) {\n${_vp_body}}\n\ntemplate <class View>\ninline void register_view_plugins(View* root_view, OptionalDirectModules& mods) {\n  register_view_plugins(root_view, &mods);\n}\n#endif\n")
  elseif(_arg_HOST STREQUAL "gtk" OR _arg_HOST STREQUAL "qt" OR _arg_HOST STREQUAL "windows")
    if("camera" IN_LIST _mods)
      if(_arg_HOST STREQUAL "windows")
        if(WIN32)
          if(NOT TARGET nve_camera_cxx)
            add_subdirectory("${_modules_dir}/camera" "${CMAKE_BINARY_DIR}/nve_os_modules/camera")
          endif()
          if(TARGET nve::camera_win_core)
            target_link_libraries(${_arg_TARGET} ${_arg_SCOPE} nve::camera_win_core)
            if(COMMAND nve_host_sanitize)
              nve_host_sanitize(nve_camera_win_core)
            endif()
            set(_nve_mod_camera 1)
            string(APPEND _includes "#include <nve/camera/NveWinCameraHost.hpp>\n")
            string(APPEND _members "  nve::camera::win::WinCameraRegistration camera_reg_;\n")
            string(APPEND _set_sink_body "    camera_reg_.set_event_sink(sink);\n")
            string(APPEND _reg_body "    rc = camera_reg_.register_with(reg, unreg, wire);\n    if (rc < 0) return rc;\n")
            string(APPEND _unreg_body "    camera_reg_.unregister();\n")
            set(_camera_accessor "  [[nodiscard]] NveCameraWinCore* camera_core() noexcept { return camera_reg_.core(); }")
          endif()
        endif()
      else()
        if(NOT TARGET nve_camera_cxx)
          add_subdirectory("${_modules_dir}/camera" "${CMAKE_BINARY_DIR}/nve_os_modules/camera")
        endif()
        if(APPLE AND TARGET nve::camera_apple_core)
          target_link_libraries(${_arg_TARGET} ${_arg_SCOPE} nve::camera_apple_core)
          if(COMMAND nve_host_sanitize)
            nve_host_sanitize(nve_camera_apple_core)
          endif()
          set(_nve_mod_camera 1)
          string(APPEND _includes "#include <apple/NveAppleCameraHost.hpp>\n")
          string(APPEND _members "  nve::camera::apple::AppleCameraRegistration camera_reg_;\n")
          string(APPEND _set_sink_body "    camera_reg_.setEventSink(sink);\n")
          string(APPEND _reg_body "    rc = camera_reg_.registerWith(reg, unreg, wire);\n    if (rc < 0) return rc;\n")
          string(APPEND _unreg_body "    camera_reg_.unregister();\n")
          set(_camera_accessor "  [[nodiscard]] NveCameraAppleCore* camera_core() noexcept { return camera_reg_.core(); }")
        elseif(UNIX AND NOT APPLE AND TARGET nve::camera_linux_core)
          target_link_libraries(${_arg_TARGET} ${_arg_SCOPE} nve::camera_linux_core)
          if(COMMAND nve_host_sanitize)
            nve_host_sanitize(nve_camera_linux_core)
          endif()
          set(_nve_mod_camera 1)
          string(APPEND _includes "#include <linux/NveLinuxCameraHost.hpp>\n")
          string(APPEND _members "  nve::camera::linux_cam::LinuxCameraRegistration camera_reg_;\n")
          string(APPEND _set_sink_body "    camera_reg_.set_event_sink(sink);\n")
          string(APPEND _reg_body "    rc = camera_reg_.register_with(reg, unreg, wire);\n    if (rc < 0) return rc;\n")
          string(APPEND _unreg_body "    camera_reg_.unregister();\n")
          set(_camera_accessor "  [[nodiscard]] NveCameraLinuxCore* camera_core() noexcept { return camera_reg_.core(); }")
        elseif(WIN32 AND TARGET nve::camera_win_core)
          target_link_libraries(${_arg_TARGET} ${_arg_SCOPE} nve::camera_win_core)
          if(COMMAND nve_host_sanitize)
            nve_host_sanitize(nve_camera_win_core)
          endif()
          set(_nve_mod_camera 1)
          string(APPEND _includes "#include <nve/camera/NveWinCameraHost.hpp>\n")
          string(APPEND _members "  nve::camera::win::WinCameraRegistration camera_reg_;\n")
          string(APPEND _set_sink_body "    camera_reg_.set_event_sink(sink);\n")
          string(APPEND _reg_body "    rc = camera_reg_.register_with(reg, unreg, wire);\n    if (rc < 0) return rc;\n")
          string(APPEND _unreg_body "    camera_reg_.unregister();\n")
          set(_camera_accessor "  [[nodiscard]] NveCameraWinCore* camera_core() noexcept { return camera_reg_.core(); }")
        endif()
      endif()
    endif()
  else()
    message(FATAL_ERROR "nve_configure_host_modules: unsupported HOST '${_arg_HOST}'")
  endif()

  if(_set_sink_body STREQUAL "")
    set(_set_sink_body "    (void)sink;\n")
  endif()
  if(_reg_body STREQUAL "")
    set(_reg_body "    (void)reg;\n    (void)unreg;\n    (void)wire;\n    return 0;\n")
  else()
    set(_reg_body "    int32_t rc = 0;\n${_reg_body}    return rc;\n")
  endif()
  if(_activate_body STREQUAL "")
    set(_activate_body "    (void)sink;\n")
  endif()

  set(_hdr_path "${_arg_OUTPUT_DIR}/nve_host_modules.generated.h")
  file(MAKE_DIRECTORY "${_arg_OUTPUT_DIR}")
  file(CONFIGURE OUTPUT "${_hdr_path}" CONTENT
"// Auto-generated by NveOsModules.cmake from -DNVE_MODULES. Do not edit or commit.
#pragma once

#include <nve/generated/nve_runtime_abi.generated.h>
@_includes@
#define NVE_MOD_CAMERA @_nve_mod_camera@
#define NVE_MOD_BLUR @_nve_mod_blur@
#define NVE_MOD_VIDEO @_nve_mod_video@
#define NVE_MOD_WEBVIEW @_nve_mod_webview@

namespace nve::host_modules {

class OptionalDirectModules final {
 public:
  void set_event_sink(NveDirectEventSink sink) noexcept {
@_set_sink_body@  }

  int32_t register_with(NveDirectRegisterOpsFn reg,
                        NveDirectUnregisterOpsFn unreg,
                        NveDirectRegisterWireBridgeFn wire) noexcept {
@_reg_body@  }

  void activate_sinks(NveDirectEventSink sink) noexcept {
@_activate_body@  }

  void unregister() noexcept {
@_unreg_body@  }

@_camera_accessor@

 private:
@_members@};
@_view_plugins_fn@
}  // namespace nve::host_modules
" @ONLY)
  target_include_directories(${_arg_TARGET} ${_arg_SCOPE} "${_arg_OUTPUT_DIR}")
endfunction()

function(nve_link_gtk_os_modules target)
  _nve_enable_apple_objc_langs()
  _nve_link_os_module_leaves(${target} gtk)
  nve_configure_host_modules(TARGET ${target} HOST gtk SCOPE PUBLIC)
endfunction()

function(nve_link_qt_os_modules target)
  _nve_enable_apple_objc_langs()
  _nve_link_os_module_leaves(${target} qt)
  nve_configure_host_modules(TARGET ${target} HOST qt SCOPE PUBLIC)
endfunction()

function(nve_link_windows_os_modules target)
  _nve_link_os_module_leaves(${target} win)
  nve_configure_host_modules(TARGET ${target} HOST windows SCOPE PUBLIC)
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
