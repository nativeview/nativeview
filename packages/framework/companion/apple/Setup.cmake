# Shared CMake configuration snippet included by Apple hosts (`hosts/macos-shell`, `hosts/ios-shell`)
# when `-DNV_ENABLE_COMPANION=ON`.
#
# Must be included BEFORE `NvHostStack.cmake` / `NvOsModules.cmake` so `NV_RUNTIME_PREBUILT_LIB`
# resolves to the unified `libnv_companion_runtime.a` staticlib (zero duplicate Rust `std`) and
# `NV_MODULES` includes the full Companion capability module set.

include_guard(GLOBAL)

# Append every optional Apple capability module required by Native View Companion.
# (`http` is a pure-Rust `impl = "rust"` module linked inside `libnv_companion_runtime.a`.)
set(_nv_companion_extra_modules
  camera
  blur
  charts
  gauge
  date-text
  shader
  video
  webview
  native-component
  context-menu
)
if(DEFINED NV_MODULES AND NOT "${NV_MODULES}" STREQUAL "")
  set(NV_MODULES "${NV_MODULES};${_nv_companion_extra_modules}")
else()
  set(NV_MODULES "${_nv_companion_extra_modules}")
endif()
list(REMOVE_DUPLICATES NV_MODULES)
unset(_nv_companion_extra_modules)

# Auto-locate `libnv_companion_runtime.a` when `NV_RUNTIME_PREBUILT_LIB` is not explicitly provided
# (skipped when `NV_RUNTIME_SKIP_CARGO=ON` for compile-only / header-only builds).
if(NOT NV_RUNTIME_PREBUILT_LIB AND NOT NV_RUNTIME_SKIP_CARGO)
  get_filename_component(_nv_comp_repo_root "${CMAKE_CURRENT_LIST_DIR}/../../../.." ABSOLUTE)
  if(DEFINED ENV{CARGO_TARGET_DIR} AND NOT "$ENV{CARGO_TARGET_DIR}" STREQUAL "")
    set(_nv_comp_target_dir "$ENV{CARGO_TARGET_DIR}")
  else()
    set(_nv_comp_target_dir "${_nv_comp_repo_root}/target")
  endif()

  if("${NV_RUNTIME_PROFILE}" STREQUAL "")
    string(TOLOWER "${CMAKE_BUILD_TYPE}" _nv_comp_bt)
    if(_nv_comp_bt STREQUAL "release"
       OR _nv_comp_bt STREQUAL "relwithdebinfo"
       OR _nv_comp_bt STREQUAL "minsizerel")
      set(_nv_comp_profile "release")
    else()
      set(_nv_comp_profile "debug")
    endif()
  else()
    string(TOLOWER "${NV_RUNTIME_PROFILE}" _nv_comp_profile)
  endif()

  set(_nv_comp_candidates)
  if(DEFINED NV_RUNTIME_CARGO_TARGET AND NOT "${NV_RUNTIME_CARGO_TARGET}" STREQUAL "")
    list(APPEND _nv_comp_candidates
      "${_nv_comp_target_dir}/${NV_RUNTIME_CARGO_TARGET}/${_nv_comp_profile}/libnv_companion_runtime.a"
    )
  elseif(IOS)
    string(TOLOWER "${CMAKE_OSX_SYSROOT}" _nv_comp_sysroot_lc)
    if(_nv_comp_sysroot_lc MATCHES "simulator")
      if(CMAKE_OSX_ARCHITECTURES MATCHES "x86_64")
        list(APPEND _nv_comp_candidates "${_nv_comp_target_dir}/x86_64-apple-ios/${_nv_comp_profile}/libnv_companion_runtime.a")
      else()
        list(APPEND _nv_comp_candidates "${_nv_comp_target_dir}/aarch64-apple-ios-sim/${_nv_comp_profile}/libnv_companion_runtime.a")
      endif()
    else()
      list(APPEND _nv_comp_candidates "${_nv_comp_target_dir}/aarch64-apple-ios/${_nv_comp_profile}/libnv_companion_runtime.a")
    endif()
  else()
    set(_nv_comp_raw_arch "${CMAKE_OSX_ARCHITECTURES}")
    list(LENGTH _nv_comp_raw_arch _nv_comp_arch_count)
    if(NOT _nv_comp_arch_count EQUAL 1)
      set(_nv_comp_raw_arch "${CMAKE_SYSTEM_PROCESSOR}")
    endif()
    if("${_nv_comp_raw_arch}" STREQUAL "")
      set(_nv_comp_raw_arch "${CMAKE_HOST_SYSTEM_PROCESSOR}")
    endif()
    string(TOLOWER "${_nv_comp_raw_arch}" _nv_comp_arch_lc)
    if(_nv_comp_arch_lc STREQUAL "arm64" OR _nv_comp_arch_lc STREQUAL "aarch64")
      set(_nv_comp_rust_arch "aarch64")
    elseif(_nv_comp_arch_lc STREQUAL "x86_64" OR _nv_comp_arch_lc STREQUAL "amd64" OR _nv_comp_arch_lc STREQUAL "x64")
      set(_nv_comp_rust_arch "x86_64")
    else()
      set(_nv_comp_rust_arch "${_nv_comp_arch_lc}")
    endif()
    list(APPEND _nv_comp_candidates
      "${_nv_comp_target_dir}/${_nv_comp_profile}/libnv_companion_runtime.a"
      "${_nv_comp_target_dir}/${_nv_comp_rust_arch}-apple-darwin/${_nv_comp_profile}/libnv_companion_runtime.a"
    )
    unset(_nv_comp_raw_arch)
    unset(_nv_comp_arch_count)
    unset(_nv_comp_arch_lc)
    unset(_nv_comp_rust_arch)
  endif()

  set(_nv_comp_found "")
  foreach(_cand IN LISTS _nv_comp_candidates)
    if(EXISTS "${_cand}")
      set(_nv_comp_found "${_cand}")
      break()
    endif()
  endforeach()

  if(_nv_comp_found)
    set(NV_RUNTIME_PREBUILT_LIB "${_nv_comp_found}")
    message(STATUS "CompanionSetup: using unified companion runtime library: ${_nv_comp_found}")
  else()
    list(JOIN _nv_comp_candidates ", " _nv_comp_cand_str)
    message(FATAL_ERROR
      "NV_ENABLE_COMPANION=ON requires the unified `libnv_companion_runtime.a` staticlib.\n"
      "Checked: ${_nv_comp_cand_str}\n"
      "Build it first with:\n"
      "  cargo build -p nativeview-companion-runtime\n"
      "(add `--release` for Release builds or `--target <triple>` for iOS), or pass:\n"
      "  -DNV_RUNTIME_PREBUILT_LIB=/path/to/libnv_companion_runtime.a"
    )
  endif()
endif()
