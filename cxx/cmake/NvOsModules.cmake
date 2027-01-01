# Shared CMake helper orchestrating Direct-First Hybrid FFI OS capability modules and optional
# component plugins for native hosts (`ios-shell`, `macos-shell`, `gtk-shell`, `qt-shell`,
# `windows-shell`).
#
# Per-module metadata is single-sourced in `packages/modules/*/Cargo.toml`
# (`[package.metadata.nativeview.{direct_host,component}]`) and emitted by `nv codegen abi` into
# `cxx/cmake/NvModuleCatalog.generated.cmake` — zero hand-maintained per-module tables here.
#
# Boundary & single-source invariants ([INV:module-and-host-boundaries], [INV:os-module-single-source]):
#   - Included ONLY by host shells (`hosts/*`), NEVER by `packages/core/*`.
#   - Routing is OS-first (`APPLE -> _apple`, `WIN32 -> _win`, `LINUX -> _linux` for Pure-OS modules;
#     header-only `_cxx` for non-Apple fallbacks; toolkit `_{gtk,qt}` strictly for explicitly
#     documented Linux display-server-coupled exceptions and GTK/Qt window-attached menu bars).
#   - Per-target `${CMAKE_CURRENT_BINARY_DIR}/generated/${TARGET}/nv_host_modules.generated.h`
#     preserves `-DNV_MODULES=...` filtering and `-DNV_MODULES=""` clean-binary guarantees.

include_guard(GLOBAL)

set(_nv_module_catalog "${CMAKE_CURRENT_LIST_DIR}/NvModuleCatalog.generated.cmake")
if(NOT EXISTS "${_nv_module_catalog}")
  message(FATAL_ERROR
    "Missing ${_nv_module_catalog}: run `cargo run --locked -p nativeview-xtask -- codegen abi` from the repository root."
  )
endif()
include("${_nv_module_catalog}")
unset(_nv_module_catalog)

set(NV_MODULES "" CACHE STRING "Semicolon-separated optional NV modules to link into host shells (e.g. camera;glass;video;webview)")

# Normalizes a semicolon- or comma-separated module list into unique lowercase snake_case tokens
# (so both directory names like `date-text` and catalog keys like `date_text` match).
function(nv_normalize_modules out_var raw_list)
  string(REPLACE "," ";" _items "${raw_list}")
  set(_out)
  foreach(_item IN LISTS _items)
    string(STRIP "${_item}" _tok)
    string(TOLOWER "${_tok}" _tok)
    string(REPLACE "-" "_" _tok "${_tok}")
    if(NOT _tok STREQUAL "" AND NOT _tok IN_LIST _out)
      list(APPEND _out "${_tok}")
    endif()
  endforeach()
  set(${out_var} "${_out}" PARENT_SCOPE)
endfunction()

function(nv_module_enabled out_var mod_name)
  nv_normalize_modules(_mods "${NV_MODULES}")
  string(TOLOWER "${mod_name}" _needle)
  string(REPLACE "-" "_" _needle "${_needle}")
  if(_needle IN_LIST _mods)
    set(${out_var} TRUE PARENT_SCOPE)
  else()
    set(${out_var} FALSE PARENT_SCOPE)
  endif()
endfunction()

macro(_nv_enable_apple_objc_langs)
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

# Adds all cataloged OS module spec subdirectories (idempotent).
function(nv_add_os_module_specs)
  get_filename_component(_repo_root "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/../.." ABSOLUTE)
  list(LENGTH NV_CATALOG_OS_SPEC_CAPS _count)
  if(_count EQUAL 0)
    return()
  endif()
  math(EXPR _last "${_count} - 1")
  foreach(_i RANGE 0 ${_last})
    list(GET NV_CATALOG_OS_SPEC_CAPS ${_i} _cap)
    list(GET NV_CATALOG_OS_SPEC_SNAKES ${_i} _snake)
    if(NOT TARGET nv_${_snake}_cxx AND EXISTS "${_repo_root}/packages/modules/${_cap}/CMakeLists.txt")
      add_subdirectory(
        "${_repo_root}/packages/modules/${_cap}"
        "${CMAKE_BINARY_DIR}/nv_os_modules/${_cap}"
      )
    endif()
  endforeach()
endfunction()

function(nv_add_apple_os_modules)
  _nv_enable_apple_objc_langs()
  nv_add_os_module_specs()
  get_filename_component(_repo_root "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/../.." ABSOLUTE)
  list(LENGTH NV_CATALOG_APPLE_EXTRA_SPEC_CAPS _extra_count)
  if(_extra_count GREATER 0)
    math(EXPR _extra_last "${_extra_count} - 1")
    foreach(_i RANGE 0 ${_extra_last})
      list(GET NV_CATALOG_APPLE_EXTRA_SPEC_CAPS ${_i} _cap)
      list(GET NV_CATALOG_APPLE_EXTRA_SPEC_GUARDS ${_i} _guard)
      if(NOT TARGET ${_guard})
        add_subdirectory(
          "${_repo_root}/packages/modules/${_cap}"
          "${CMAKE_BINARY_DIR}/nv_os_modules/${_cap}"
        )
      endif()
    endforeach()
  endif()
  set(_apple_os_targets ${NV_CATALOG_APPLE_OS_TARGETS})
  if(NOT IOS)
    list(APPEND _apple_os_targets ${NV_CATALOG_APPLE_MACOS_ONLY_OS_TARGETS})
  endif()
  set(NV_APPLE_OS_MODULE_TARGETS ${_apple_os_targets} PARENT_SCOPE)
endfunction()

# Declarative OS-first leaf resolver driven by `NvModuleCatalog.generated.cmake`.
function(nv_resolve_os_module_leaf_suffix out_var snake host_suffix)
  if(host_suffix STREQUAL "win" OR WIN32)
    set(_target_os "win")
  elseif(APPLE)
    set(_target_os "apple")
  else()
    set(_target_os "linux")
  endif()

  if(snake IN_LIST NV_CATALOG_ROUTING_PURE_OS)
    set(_resolved "${_target_os}")
  elseif(snake IN_LIST NV_CATALOG_ROUTING_HEADER_FALLBACK_NON_APPLE)
    if(_target_os STREQUAL "apple")
      set(_resolved "apple")
    elseif(_target_os STREQUAL "win" AND TARGET "nv::${snake}_win")
      set(_resolved "win")
    else()
      set(_resolved "cxx")
    endif()
  elseif(snake IN_LIST NV_CATALOG_ROUTING_LINUX_TOOLKIT_EXCEPTIONS)
    if(_target_os STREQUAL "linux" AND (host_suffix STREQUAL "gtk" OR host_suffix STREQUAL "qt"))
      set(_resolved "${host_suffix}")
    else()
      set(_resolved "${_target_os}")
    endif()
  elseif(snake IN_LIST NV_CATALOG_ROUTING_WINDOW_TOOLKIT_EXCEPTIONS)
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

# Applies `nv_host_sanitize` at most once per target across component and direct_host bindings.
function(_nv_sanitize_targets)
  if(NOT COMMAND nv_host_sanitize)
    return()
  endif()
  get_property(_sanitized_targets GLOBAL PROPERTY _NV_HOST_SANITIZED_TARGETS)
  foreach(_raw IN LISTS ARGN)
    if(TARGET ${_raw} AND NOT "${_raw}" IN_LIST _sanitized_targets)
      nv_host_sanitize(${_raw})
      list(APPEND _sanitized_targets "${_raw}")
      set_property(GLOBAL APPEND PROPERTY _NV_HOST_SANITIZED_TARGETS "${_raw}")
    endif()
  endforeach()
endfunction()

function(_nv_link_os_module_leaves target suffix)
  get_filename_component(_repo_root "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/../.." ABSOLUTE)
  nv_add_os_module_specs()
  target_include_directories(${target} PRIVATE "${_repo_root}/cxx/include")
  set(_leaf_targets)
  foreach(_snake IN LISTS NV_CATALOG_DEFAULT_OS_LINK_SNAKES)
    nv_resolve_os_module_leaf_suffix(_leaf_suffix "${_snake}" "${suffix}")
    set(_raw "nv_${_snake}_${_leaf_suffix}")
    set(_alias "nv::${_snake}_${_leaf_suffix}")
    if(NOT TARGET ${_alias})
      message(FATAL_ERROR
        "NvOsModules.cmake: expected target '${_alias}' was not created. "
        "Ensure the platform toolkit package (OBJC/OBJCXX / GTK4 / Qt6::Widgets) is found before calling nv_link_${suffix}_os_modules()."
      )
    endif()
    target_link_libraries(${target} PRIVATE ${_alias})
    # Header-only toolkit leaves (`nv_define_os_module`) ride along with the resolved OS leaf.
    set(_toolkit "nv::${_snake}_${suffix}")
    if(NOT _leaf_suffix STREQUAL suffix AND TARGET ${_toolkit})
      get_target_property(_toolkit_type ${_toolkit} TYPE)
      if(_toolkit_type STREQUAL "INTERFACE_LIBRARY")
        target_link_libraries(${target} PRIVATE ${_toolkit})
      endif()
    endif()
    if(NOT _leaf_suffix STREQUAL "cxx")
      list(APPEND _leaf_targets ${_raw})
    endif()
  endforeach()
  if(_leaf_targets)
    _nv_sanitize_targets(${_leaf_targets})
  endif()
endfunction()

function(nv_link_apple_os_modules target)
  _nv_enable_apple_objc_langs()
  _nv_link_os_module_leaves(${target} apple)
endfunction()

# Ensures an optional module subdirectory is added once and sanitized if `nv_host_sanitize` exists.
function(_nv_ensure_opt_module rel_dir guard_target)
  get_filename_component(_repo_root "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/../.." ABSOLUTE)
  string(REPLACE "/" "_" _bin_name "${rel_dir}")
  if(NOT TARGET ${guard_target})
    add_subdirectory("${_repo_root}/packages/modules/${rel_dir}" "${CMAKE_BINARY_DIR}/nv_opt_modules/${_bin_name}")
  endif()
  if(ARGN)
    _nv_sanitize_targets(${ARGN})
  endif()
endfunction()

# Registers all cataloged optional Apple component-plugin targets (used by `macos-shell` test
# targets without forcing them onto the default `nv_macos_shell` executable).
function(nv_add_apple_optional_modules)
  foreach(_m IN LISTS NV_CATALOG_COMPONENT_PLUGINS)
    string(TOUPPER "${_m}" _up)
    if("apple" IN_LIST NV_CATALOG_COMPONENT_${_up}_BACKENDS)
      _nv_ensure_opt_module(
        "${NV_CATALOG_COMPONENT_${_up}_APPLE_SUBDIR}"
        "${NV_CATALOG_COMPONENT_${_up}_APPLE_TARGET}"
        ${NV_CATALOG_COMPONENT_${_up}_APPLE_RAW_TARGETS}
      )
    endif()
  endforeach()
endfunction()

# Links the platform-supported subset of optional NV modules (from `${NV_MODULES}` or an
# explicit `EXPLICIT_MODULES MODULES <list>` override) onto `TARGET` and generates
# `${OUTPUT_DIR}/nv_host_modules.generated.h` from `NvModuleCatalog.generated.cmake`.
function(nv_configure_host_modules)
  cmake_parse_arguments(PARSE_ARGV 0 _arg "EXPLICIT_MODULES" "TARGET;HOST;SCOPE;OUTPUT_DIR" "MODULES")
  if(_arg_UNPARSED_ARGUMENTS)
    message(FATAL_ERROR "nv_configure_host_modules: unparsed arguments: ${_arg_UNPARSED_ARGUMENTS}")
  endif()
  if(NOT _arg_TARGET OR NOT _arg_HOST)
    message(FATAL_ERROR "nv_configure_host_modules: TARGET and HOST are required")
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
    set(_raw_mods "${NV_MODULES}")
  endif()

  nv_normalize_modules(_mods "${_raw_mods}")
  foreach(_m IN LISTS _mods)
    if(NOT _m IN_LIST NV_CATALOG_OPTIONAL_MODULES)
      string(JOIN ";" _known_str ${NV_CATALOG_OPTIONAL_MODULES})
      message(FATAL_ERROR
        "nv_configure_host_modules: unknown module '${_m}' (known modules: ${_known_str})"
      )
    endif()
  endforeach()

  set(_is_apple_host FALSE)
  if(_arg_HOST STREQUAL "macos" OR _arg_HOST STREQUAL "ios")
    set(_is_apple_host TRUE)
    set(_backend "apple")
    set(_direct_os "apple")
  elseif(_arg_HOST STREQUAL "gtk" OR _arg_HOST STREQUAL "qt")
    set(_backend "${_arg_HOST}")
    if(APPLE)
      set(_direct_os "apple")
    elseif(UNIX)
      set(_direct_os "linux")
    elseif(WIN32)
      set(_direct_os "windows")
    else()
      set(_direct_os "")
    endif()
  elseif(_arg_HOST STREQUAL "windows")
    set(_backend "windows")
    if(WIN32)
      set(_direct_os "windows")
    else()
      set(_direct_os "")
    endif()
  else()
    message(FATAL_ERROR "nv_configure_host_modules: unsupported HOST '${_arg_HOST}'")
  endif()

  string(TOUPPER "${_backend}" _backend_up)
  string(TOUPPER "${_direct_os}" _direct_os_up)
  get_filename_component(_repo_root "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/../.." ABSOLUTE)

  set(_includes "")
  set(_objc_includes "")
  set(_members "")
  set(_set_sink_body "")
  set(_reg_body "")
  set(_activate_body "")
  set(_unreg_body "")
  set(_vp_body "  (void)root_view;\n  (void)mods;\n")
  set(_has_apple_view_plugins FALSE)
  set(_cp_body "  (void)host;\n  (void)mods;\n")
  set(_defines "")
  set(_accessors "")
  set(_enabled_accessors "")
  set(_linked_targets "")

  foreach(_m IN LISTS NV_CATALOG_OPTIONAL_MODULES)
    string(TOUPPER "${_m}" _up)
    set(_mod_enabled 0)

    if(_m IN_LIST _mods)
      # 1) Component-plugin binding for this host backend (if declared in catalog).
      if(_m IN_LIST NV_CATALOG_COMPONENT_PLUGINS AND _backend IN_LIST NV_CATALOG_COMPONENT_${_up}_BACKENDS)
        set(_cp "NV_CATALOG_COMPONENT_${_up}_${_backend_up}")
        _nv_ensure_opt_module("${${_cp}_SUBDIR}" "${${_cp}_TARGET}" ${${_cp}_RAW_TARGETS})
        if(TARGET ${${_cp}_TARGET})
          target_link_libraries(${_arg_TARGET} ${_arg_SCOPE} ${${_cp}_TARGET})
          list(APPEND _linked_targets "${${_cp}_TARGET}")
          set(_mod_enabled 1)
          if(${_cp}_OBJC)
            string(APPEND _objc_includes "#import ${${_cp}_HEADER}\n")
          else()
            string(APPEND _includes "#include ${${_cp}_HEADER}\n")
          endif()
          set(_arg_expr "")
          if(NOT "${${_cp}_DIRECT_HOST_ARG}" STREQUAL "")
            set(_arg_expr "mods ? mods->${${_cp}_DIRECT_HOST_ARG}() : nullptr")
          endif()
          if(_is_apple_host)
            set(_has_apple_view_plugins TRUE)
            if("${${_cp}_DIRECT_HOST_ARG}" STREQUAL "")
              string(APPEND _vp_body "  detail::register_one_view_plugin<&${${_cp}_FACTORY}>(root_view);\n")
            else()
              string(APPEND _vp_body "  detail::register_one_view_plugin_with_arg<&${${_cp}_FACTORY}, &OptionalDirectModules::${${_cp}_DIRECT_HOST_ARG}>(root_view, mods);\n")
            endif()
          else()
            string(APPEND _cp_body "  host.register_component(${${_cp}_FACTORY}(${_arg_expr}));\n")
          endif()
        endif()
      endif()

      # 2) Direct-FFI host binding for this toolkit backend (if declared) or target OS.
      if(_m IN_LIST NV_CATALOG_OPTIONAL_DIRECT_HOSTS)
        set(_dh_key "")
        if(_backend IN_LIST NV_CATALOG_DIRECT_HOST_${_up}_OS_LIST)
          set(_dh_key "${_backend}")
        elseif(NOT _direct_os STREQUAL "" AND _direct_os IN_LIST NV_CATALOG_DIRECT_HOST_${_up}_OS_LIST)
          set(_dh_key "${_direct_os}")
        endif()
        if(NOT _dh_key STREQUAL "")
          string(TOUPPER "${_dh_key}" _dh_key_up)
          set(_dp "NV_CATALOG_DIRECT_HOST_${_up}_${_dh_key_up}")
          set(_skip_dh FALSE)
          if(${_dp}_APPLE_HOST_ONLY AND NOT _is_apple_host)
            set(_skip_dh TRUE)
          endif()
          if(_arg_HOST STREQUAL "windows" AND _dh_key STREQUAL "windows" AND NOT WIN32 AND NOT ${_dp}_PORTABLE)
            set(_skip_dh TRUE)
          endif()
          if(NOT _skip_dh)
            if(NOT TARGET ${${_dp}_GUARD_TARGET})
              string(REPLACE "/" "_" _dh_bin "${${_dp}_SUBDIR}")
              add_subdirectory(
                "${_repo_root}/packages/modules/${${_dp}_SUBDIR}"
                "${CMAKE_BINARY_DIR}/nv_os_modules/${_dh_bin}"
              )
            endif()
            if(TARGET ${${_dp}_TARGET})
              if(NOT "${${_dp}_TARGET}" IN_LIST _linked_targets)
                target_link_libraries(${_arg_TARGET} ${_arg_SCOPE} ${${_dp}_TARGET})
                list(APPEND _linked_targets "${${_dp}_TARGET}")
              endif()
              if(${_dp}_RAW_TARGETS)
                _nv_sanitize_targets(${${_dp}_RAW_TARGETS})
              endif()
              set(_mod_enabled 1)
              string(APPEND _includes "#include ${${_dp}_INCLUDE}\n")
              string(APPEND _members "${${_dp}_MEMBERS}")
              string(APPEND _set_sink_body "${${_dp}_SET_SINK}")
              string(APPEND _reg_body "${${_dp}_REGISTER}")
              string(APPEND _activate_body "${${_dp}_ACTIVATE}")
              string(APPEND _unreg_body "${${_dp}_UNREGISTER}")
              if(DEFINED NV_CATALOG_DIRECT_HOST_${_up}_CORE_ACCESSOR AND NOT "${${_dp}_CORE_ACCESSOR_TYPE}" STREQUAL "")
                set(_acc_name "${NV_CATALOG_DIRECT_HOST_${_up}_CORE_ACCESSOR}")
                string(APPEND _accessors "  [[nodiscard]] ${${_dp}_CORE_ACCESSOR_TYPE} ${_acc_name}() noexcept { return ${${_dp}_CORE_ACCESSOR_EXPR}; }\n")
                list(APPEND _enabled_accessors "${_acc_name}")
              endif()
            endif()
          endif()
        endif()
      endif()
    endif()

    string(APPEND _defines "#define NV_MOD_${_up} ${_mod_enabled}\n")
  endforeach()

  foreach(_acc IN LISTS NV_CATALOG_CORE_ACCESSORS)
    if(NOT _acc IN_LIST _enabled_accessors)
      string(APPEND _accessors "  [[nodiscard]] void* ${_acc}() noexcept { return nullptr; }\n")
    endif()
  endforeach()

  if(NOT _objc_includes STREQUAL "")
    string(APPEND _includes "#ifdef __OBJC__\n${_objc_includes}#endif\n")
  endif()

  set(_view_plugins_fn "")
  if(_is_apple_host)
    set(_vp_helpers "")
    if(_has_apple_view_plugins)
      set(_vp_helpers "namespace detail {\ntemplate <auto FactoryFn, class View>\ninline void register_one_view_plugin(View* root_view) {\n  using Traits = nv::apple::LazyPluginTraits<FactoryFn>;\n  if constexpr (Traits::kHasDescriptor) {\n    [root_view registerLazyTablePlugin:nv::apple::LazyPluginDescriptor{\n        Traits::kTableKey, Traits::kPriority, &Traits::create, nullptr, Traits::kLeafMeasurer}];\n  } else {\n    [root_view registerTablePlugin:FactoryFn()];\n  }\n}\n\ntemplate <auto FactoryFn, auto AccessorFn, class View>\ninline void register_one_view_plugin_with_arg(View* root_view, OptionalDirectModules* mods) {\n  using Traits = nv::apple::LazyPluginTraits<FactoryFn>;\n  if constexpr (Traits::kHasDescriptor) {\n    [root_view registerLazyTablePlugin:nv::apple::LazyPluginDescriptor{\n        Traits::kTableKey,\n        Traits::kPriority,\n        +[](void* ctx) -> std::shared_ptr<nv::apple::ComponentPlugin> {\n          auto* m = static_cast<OptionalDirectModules*>(ctx);\n          return FactoryFn(m ? (m->*AccessorFn)() : nullptr);\n        },\n        static_cast<void*>(mods),\n        Traits::kLeafMeasurer}];\n  } else {\n    [root_view registerTablePlugin:FactoryFn(mods ? (mods->*AccessorFn)() : nullptr)];\n  }\n}\n}  // namespace detail\n\n")
    endif()
    set(_view_plugins_fn "\n#ifdef __OBJC__\n${_vp_helpers}template <class View>\ninline void register_view_plugins(View* root_view, OptionalDirectModules* mods) {\n${_vp_body}}\n\ntemplate <class View>\ninline void register_view_plugins(View* root_view, OptionalDirectModules& mods) {\n  register_view_plugins(root_view, &mods);\n}\n#endif\n")
  else()
    set(_view_plugins_fn "\ntemplate <class Host>\ninline void register_component_plugins(Host& host, OptionalDirectModules* mods = nullptr) {\n${_cp_body}}\n\ntemplate <class Host>\ninline void register_component_plugins(Host& host, OptionalDirectModules& mods) {\n  register_component_plugins(host, &mods);\n}\n")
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

  set(_hdr_path "${_arg_OUTPUT_DIR}/nv_host_modules.generated.h")
  file(MAKE_DIRECTORY "${_arg_OUTPUT_DIR}")
  file(CONFIGURE OUTPUT "${_hdr_path}" CONTENT
"// Auto-generated by NvOsModules.cmake from NvModuleCatalog.generated.cmake + -DNV_MODULES. Do not edit or commit.
#pragma once

#include <nv/generated/nv_runtime_abi.generated.h>
@_includes@
@_defines@
namespace nv::host_modules {

class OptionalDirectModules final {
 public:
  void set_event_sink(NvDirectEventSink sink) noexcept {
@_set_sink_body@  }

  int32_t register_with(NvDirectRegisterOpsFn reg,
                        NvDirectUnregisterOpsFn unreg,
                        NvDirectRegisterWireBridgeFn wire) noexcept {
@_reg_body@  }

  void activate_sinks(NvDirectEventSink sink) noexcept {
@_activate_body@  }

  void unregister() noexcept {
@_unreg_body@  }

@_accessors@
 private:
@_members@};
@_view_plugins_fn@
}  // namespace nv::host_modules
" @ONLY)
  target_include_directories(${_arg_TARGET} ${_arg_SCOPE} "${_arg_OUTPUT_DIR}")
endfunction()

function(nv_link_gtk_os_modules target)
  _nv_enable_apple_objc_langs()
  _nv_link_os_module_leaves(${target} gtk)
  nv_configure_host_modules(TARGET ${target} HOST gtk SCOPE PRIVATE)
endfunction()

function(nv_link_qt_os_modules target)
  _nv_enable_apple_objc_langs()
  _nv_link_os_module_leaves(${target} qt)
  nv_configure_host_modules(TARGET ${target} HOST qt SCOPE PRIVATE)
endfunction()

function(nv_link_windows_os_modules target)
  _nv_link_os_module_leaves(${target} win)
  nv_configure_host_modules(TARGET ${target} HOST windows SCOPE PRIVATE)
endfunction()

# Links the `app-scene` Direct-FFI leaf (`nv::app_scene_{win,gtk,qt,linux}`) onto a host target.
function(nv_link_app_scene_module target leaf_suffix)
  get_filename_component(_repo_root "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/../.." ABSOLUTE)
  if(NOT TARGET nv_app_scene_cxx)
    add_subdirectory(
      "${_repo_root}/packages/modules/app-scene"
      "${CMAKE_BINARY_DIR}/nv_os_modules/app-scene"
    )
  endif()
  set(_raw "nv_app_scene_${leaf_suffix}")
  set(_alias "nv::app_scene_${leaf_suffix}")
  if(NOT TARGET ${_alias})
    message(FATAL_ERROR "NvOsModules.cmake: expected target '${_alias}' was not created.")
  endif()
  target_link_libraries(${target} PRIVATE ${_alias})
  _nv_sanitize_targets(${_raw})
  if(TARGET nv_app_scene_linux AND (leaf_suffix STREQUAL "gtk" OR leaf_suffix STREQUAL "qt"))
    _nv_sanitize_targets(nv_app_scene_linux)
  endif()
endfunction()

# Builds a real `cdylib` app implementing `NV_IFACE_SURFACE` + `NV_IFACE_DIRECT_HOST` and
# defines `NV_TEST_DIRECT_OS_APP_MODULE` on `test_target` for end-to-end host tests.
function(nv_use_direct_os_app_fixture test_target prefix)
  get_filename_component(_repo_root "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/../.." ABSOLUTE)
  nv_add_os_module_specs()
  set(_fx "${prefix}_direct_os_app")
  if(NOT TARGET ${_fx})
    add_library(${_fx} SHARED "${_repo_root}/cxx/tests/direct_os_app_fixture.cpp")
    target_compile_definitions(${_fx} PRIVATE NV_BUILDING_LIBRARY=1)
    target_link_libraries(${_fx} PRIVATE
      nv::clipboard_cxx nv::filesystem_cxx nv::secure_store_cxx
      nv::linking_cxx nv::system_env_cxx nv::haptics_cxx)
    set_target_properties(${_fx} PROPERTIES
      CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF
      CXX_VISIBILITY_PRESET hidden)
  endif()
  target_compile_definitions(${test_target} PRIVATE NV_TEST_DIRECT_OS_APP_MODULE="$<TARGET_FILE:${_fx}>")
  add_dependencies(${test_target} ${_fx})
endfunction()
