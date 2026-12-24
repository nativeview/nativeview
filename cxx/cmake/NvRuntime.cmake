# Shared CMake helper exposing `nv::runtime` and `nativeview::runtime` (`libnv_runtime`) to native
# C/C++/Apple/Android/Win32 hosts via the single-entry `nv_runtime_get_interface` C ABI.
#
# Usage:
#   include("${CMAKE_CURRENT_LIST_DIR}/NvRuntime.cmake")
#   target_link_libraries(my_host PRIVATE nativeview::host_cxx nativeview::runtime)
#
# Configuration knobs:
#   -DNV_RUNTIME_PREBUILT_LIB=/path/to/libnv_runtime.a   Use a prebuilt library (skips Cargo)
#   -DNV_RUNTIME_SKIP_CARGO=ON                           Expose headers without invoking Cargo
#   -DNV_RUNTIME_PROFILE=debug|release                   Cargo profile (defaults from CMAKE_BUILD_TYPE)
#   -DNV_RUNTIME_NO_DEFAULT_FEATURES=ON                  Omit default embedded `wire` feature
#   -DNV_RUNTIME_FEATURES="feat1,feat2"                  Optional extra Cargo features
#   -DNV_RUNTIME_CARGO_TARGET=<triple>                   Optional Cargo cross-compile target
#
# Auto-detection:
#   If `NV_RUNTIME_PREBUILT_LIB` is set, or `${NV_SDK_ROOT}/lib/<target-triple>/libnv_runtime.{a,lib}`
#   (or `nv_runtime.lib` on Windows) exists, creates an IMPORTED `nativeview::runtime` target directly
#   and forces `NV_RUNTIME_SKIP_CARGO=ON` with zero Rust/Cargo invocation.

include_guard(GLOBAL)

include(GNUInstallDirs)
include("${CMAKE_CURRENT_LIST_DIR}/NvCargoEnv.cmake")
include("${CMAKE_CURRENT_LIST_DIR}/NvCodegen.cmake")
nv_ensure_abi_codegen()

function(_nv_detect_runtime_triple out_triple)
  nv_resolve_cargo_target(_triple "${NV_RUNTIME_CARGO_TARGET}")
  if(NOT "${_triple}" STREQUAL "")
    set(${out_triple} "${_triple}" PARENT_SCOPE)
    return()
  endif()

  set(_raw_arch "${CMAKE_SYSTEM_PROCESSOR}")
  if(APPLE AND NOT IOS AND CMAKE_OSX_ARCHITECTURES)
    list(LENGTH CMAKE_OSX_ARCHITECTURES _osx_arch_count)
    if(_osx_arch_count EQUAL 1)
      set(_raw_arch "${CMAKE_OSX_ARCHITECTURES}")
    endif()
  endif()
  if("${_raw_arch}" STREQUAL "")
    set(_raw_arch "${CMAKE_HOST_SYSTEM_PROCESSOR}")
  endif()
  string(TOLOWER "${_raw_arch}" _arch_lc)
  if(_arch_lc STREQUAL "arm64" OR _arch_lc STREQUAL "aarch64")
    set(_arch "aarch64")
  elseif(_arch_lc STREQUAL "x86_64" OR _arch_lc STREQUAL "amd64" OR _arch_lc STREQUAL "x64")
    set(_arch "x86_64")
  elseif(_arch_lc STREQUAL "i686" OR _arch_lc STREQUAL "i386" OR _arch_lc STREQUAL "x86")
    set(_arch "i686")
  else()
    set(_arch "${_arch_lc}")
  endif()

  if(APPLE AND NOT IOS)
    set(_triple "${_arch}-apple-darwin")
  elseif(WIN32)
    if(MSVC)
      set(_triple "${_arch}-pc-windows-msvc")
    else()
      set(_triple "${_arch}-pc-windows-gnu")
    endif()
  elseif(UNIX)
    set(_triple "${_arch}-unknown-linux-gnu")
  else()
    set(_triple "")
  endif()
  set(${out_triple} "${_triple}" PARENT_SCOPE)
endfunction()

function(_nv_find_sdk_prebuilt_runtime repo_root out_lib_path)
  _nv_detect_runtime_triple(_triple)
  if("${_triple}" STREQUAL "")
    set(${out_lib_path} "" PARENT_SCOPE)
    return()
  endif()

  set(_sdk_roots)
  if(DEFINED NV_SDK_ROOT AND NOT "${NV_SDK_ROOT}" STREQUAL "")
    list(APPEND _sdk_roots "${NV_SDK_ROOT}")
  endif()
  if(DEFINED ENV{NV_SDK_ROOT} AND NOT "$ENV{NV_SDK_ROOT}" STREQUAL "")
    list(APPEND _sdk_roots "$ENV{NV_SDK_ROOT}")
  endif()
  list(APPEND _sdk_roots "${repo_root}")
  list(REMOVE_DUPLICATES _sdk_roots)

  if(NV_ENABLE_COMPANION)
    set(_lib_stem "nv_companion_runtime")
  else()
    set(_lib_stem "nv_runtime")
  endif()

  if(WIN32 AND MSVC)
    set(_lib_names "${_lib_stem}.lib" "lib${_lib_stem}.lib" "lib${_lib_stem}.a")
  elseif(WIN32)
    set(_lib_names "lib${_lib_stem}.a" "lib${_lib_stem}.lib" "${_lib_stem}.lib")
  else()
    set(_lib_names "lib${_lib_stem}.a" "lib${_lib_stem}.lib")
  endif()

  foreach(_root IN LISTS _sdk_roots)
    foreach(_name IN LISTS _lib_names)
      set(_cand "${_root}/lib/${_triple}/${_name}")
      if(EXISTS "${_cand}")
        set(${out_lib_path} "${_cand}" PARENT_SCOPE)
        return()
      endif()
    endforeach()
  endforeach()

  set(${out_lib_path} "" PARENT_SCOPE)
endfunction()

if(NOT TARGET nv_runtime)
  get_filename_component(_nv_rt_repo_root "${CMAKE_CURRENT_LIST_DIR}/../.." ABSOLUTE)

  set(NV_RUNTIME_PREBUILT_LIB "" CACHE FILEPATH "Optional prebuilt libnv_runtime static library path")
  option(NV_STATIC_APP "Link app crate statically into host via nv_get_interface (NV_STATIC_APP=1)" OFF)
  option(NV_RUNTIME_SKIP_CARGO "Expose nv::runtime headers without invoking Cargo (compile-only builds)" OFF)
  set(NV_RUNTIME_PROFILE "" CACHE STRING "Cargo profile for building nativeview-runtime (debug or release; empty derives from CMAKE_BUILD_TYPE)")
  option(NV_RUNTIME_NO_DEFAULT_FEATURES "Build nativeview-runtime with --no-default-features (disables embedded wire pairing)" OFF)
  set(NV_RUNTIME_FEATURES "" CACHE STRING "Optional comma-separated extra Cargo features for nativeview-runtime")
  set(NV_RUNTIME_CARGO_TARGET "" CACHE STRING "Optional Rust target triple for cross-compiling nativeview-runtime")

  if(NV_ENABLE_COMPANION)
    if(ANDROID)
      set(_nv_rt_cargo_pkg "nativeview-companion-android")
      set(_nv_rt_lib_name "libnv_companion_android.a")
    else()
      set(_nv_rt_cargo_pkg "nativeview-companion-runtime")
      if(WIN32 AND MSVC)
        set(_nv_rt_lib_name "nv_companion_runtime.lib")
      else()
        set(_nv_rt_lib_name "libnv_companion_runtime.a")
      endif()
    endif()
  else()
    set(_nv_rt_cargo_pkg "nativeview-runtime")
    if(WIN32 AND MSVC)
      set(_nv_rt_lib_name "nv_runtime.lib")
    else()
      set(_nv_rt_lib_name "libnv_runtime.a")
    endif()
  endif()

  set(_nv_rt_is_multiconfig FALSE)
  set(_nv_rt_headers_only FALSE)
  set(_nv_rt_is_prebuilt FALSE)
  set(_nv_rt_lib_path "")

  if(NV_RUNTIME_PREBUILT_LIB)
    if(NOT EXISTS "${NV_RUNTIME_PREBUILT_LIB}")
      message(FATAL_ERROR
        "NvRuntime.cmake: NV_RUNTIME_PREBUILT_LIB does not exist: '${NV_RUNTIME_PREBUILT_LIB}'"
      )
    endif()
    set(_nv_rt_lib_path "${NV_RUNTIME_PREBUILT_LIB}")
    set(_nv_rt_is_prebuilt TRUE)
    if(DEFINED CACHE{NV_RUNTIME_PREBUILT_LIB} AND NOT "$CACHE{NV_RUNTIME_PREBUILT_LIB}" STREQUAL "")
      set(NV_RUNTIME_SKIP_CARGO ON CACHE BOOL "Expose nv::runtime headers without invoking Cargo (compile-only builds)" FORCE)
    else()
      set(NV_RUNTIME_SKIP_CARGO ON)
    endif()
  else()
    _nv_find_sdk_prebuilt_runtime("${_nv_rt_repo_root}" _nv_rt_sdk_prebuilt)
    if(_nv_rt_sdk_prebuilt)
      set(_nv_rt_lib_path "${_nv_rt_sdk_prebuilt}")
      set(_nv_rt_is_prebuilt TRUE)
      set(NV_RUNTIME_SKIP_CARGO ON CACHE BOOL "Expose nv::runtime headers without invoking Cargo (compile-only builds)" FORCE)
      message(STATUS "NvRuntime.cmake: using prebuilt SDK runtime library: ${_nv_rt_lib_path}")
    elseif(NV_RUNTIME_SKIP_CARGO)
      set(_nv_rt_headers_only TRUE)
    elseif(EXISTS "${_nv_rt_repo_root}/sdk-manifest.json" AND NOT EXISTS "${_nv_rt_repo_root}/Cargo.toml")
      set(_nv_rt_headers_only TRUE)
      set(NV_RUNTIME_SKIP_CARGO ON CACHE BOOL "Expose nv::runtime headers without invoking Cargo (compile-only builds)" FORCE)
      message(STATUS
        "NvRuntime.cmake: packaged SDK detected without prebuilt ${_nv_rt_lib_name}; "
        "configuring header-only nativeview::runtime (pass -DNV_RUNTIME_PREBUILT_LIB=<path> to link ${_nv_rt_lib_name})"
      )
    else()
      find_program(_nv_rt_cargo_bin cargo
        HINTS
          "$ENV{CARGO_HOME}/bin"
          "$ENV{HOME}/.cargo/bin"
          "$ENV{USERPROFILE}/.cargo/bin"
      )
      if(NOT _nv_rt_cargo_bin)
        message(FATAL_ERROR
          "NvRuntime.cmake: 'cargo' was not found. Install Rust/Cargo or pass "
          "-DNV_RUNTIME_PREBUILT_LIB=/path/to/${_nv_rt_lib_name} (or -DNV_RUNTIME_SKIP_CARGO=ON for header-only builds)."
        )
      endif()

      if(DEFINED ENV{CARGO_TARGET_DIR} AND NOT "$ENV{CARGO_TARGET_DIR}" STREQUAL "")
        set(_nv_rt_target_dir "$ENV{CARGO_TARGET_DIR}")
      else()
        set(_nv_rt_target_dir "${_nv_rt_repo_root}/target")
      endif()

      set(_nv_rt_cargo_args rustc --locked -p "${_nv_rt_cargo_pkg}" --lib --crate-type staticlib)
      if(NV_RUNTIME_NO_DEFAULT_FEATURES)
        list(APPEND _nv_rt_cargo_args --no-default-features)
      endif()
      if(NV_RUNTIME_FEATURES)
        # Accept a CMake list (`a;b`) or a comma list; cargo takes one comma-separated argument.
        list(JOIN NV_RUNTIME_FEATURES "," _nv_rt_features)
        list(APPEND _nv_rt_cargo_args --features "${_nv_rt_features}")
      endif()
      nv_resolve_cargo_target(_nv_rt_cargo_target "${NV_RUNTIME_CARGO_TARGET}")

      set(_nv_rt_cargo_env)
      if(_nv_rt_cargo_target)
        list(APPEND _nv_rt_cargo_args --target "${_nv_rt_cargo_target}")
        set(_nv_rt_target_prefix "${_nv_rt_target_dir}/${_nv_rt_cargo_target}")
        nv_resolve_cargo_env("${_nv_rt_cargo_target}" _nv_rt_cargo_env)
      else()
        set(_nv_rt_target_prefix "${_nv_rt_target_dir}")
      endif()

      if(_nv_rt_cargo_env)
        set(_nv_rt_cargo_cmd "${CMAKE_COMMAND}" -E env ${_nv_rt_cargo_env} "${_nv_rt_cargo_bin}")
      else()
        set(_nv_rt_cargo_cmd "${_nv_rt_cargo_bin}")
      endif()

      if("${NV_RUNTIME_PROFILE}" STREQUAL "" AND CMAKE_CONFIGURATION_TYPES)
        # Multi-config generators (Xcode, Visual Studio): derive Cargo profile per `$<CONFIG>`.
        set(_nv_rt_is_multiconfig TRUE)
        set(_nv_rt_debug_path "${_nv_rt_target_prefix}/debug/${_nv_rt_lib_name}")
        set(_nv_rt_release_path "${_nv_rt_target_prefix}/release/${_nv_rt_lib_name}")
        add_custom_target(nv_runtime_cargo_build
          COMMAND ${_nv_rt_cargo_cmd} ${_nv_rt_cargo_args} $<$<NOT:$<CONFIG:Debug>>:--release>
          WORKING_DIRECTORY "${_nv_rt_repo_root}"
          BYPRODUCTS "${_nv_rt_debug_path}" "${_nv_rt_release_path}"
          COMMENT "Building ${_nv_rt_cargo_pkg} staticlib ($<CONFIG>)"
          COMMAND_EXPAND_LISTS
          VERBATIM
        )
      else()
        if("${NV_RUNTIME_PROFILE}" STREQUAL "")
          string(TOLOWER "${CMAKE_BUILD_TYPE}" _nv_rt_build_type)
          if(_nv_rt_build_type STREQUAL "release"
             OR _nv_rt_build_type STREQUAL "relwithdebinfo"
             OR _nv_rt_build_type STREQUAL "minsizerel")
            set(_nv_rt_profile "release")
          else()
            set(_nv_rt_profile "debug")
          endif()
        else()
          string(TOLOWER "${NV_RUNTIME_PROFILE}" _nv_rt_profile)
        endif()
        if(NOT _nv_rt_profile STREQUAL "debug" AND NOT _nv_rt_profile STREQUAL "release")
          message(FATAL_ERROR
            "NvRuntime.cmake: invalid NV_RUNTIME_PROFILE='${NV_RUNTIME_PROFILE}' (expected 'debug' or 'release')"
          )
        endif()
        if(_nv_rt_profile STREQUAL "release")
          list(APPEND _nv_rt_cargo_args --release)
        endif()
        set(_nv_rt_lib_path "${_nv_rt_target_prefix}/${_nv_rt_profile}/${_nv_rt_lib_name}")
        add_custom_target(nv_runtime_cargo_build
          COMMAND ${_nv_rt_cargo_cmd} ${_nv_rt_cargo_args}
          WORKING_DIRECTORY "${_nv_rt_repo_root}"
          BYPRODUCTS "${_nv_rt_lib_path}"
          COMMENT "Building ${_nv_rt_cargo_pkg} staticlib (${_nv_rt_profile})"
          COMMAND_EXPAND_LISTS
          VERBATIM
        )
      endif()
    endif()
  endif()

  if(_nv_rt_headers_only)
    add_library(nv_runtime INTERFACE IMPORTED GLOBAL)
    add_library(nv::runtime ALIAS nv_runtime)
    add_library(nativeview::runtime ALIAS nv_runtime)
    set_target_properties(nv_runtime PROPERTIES
      INTERFACE_INCLUDE_DIRECTORIES "$<BUILD_INTERFACE:${_nv_rt_repo_root}/packages/core/host-cxx/include>"
    )
    set_property(GLOBAL PROPERTY NV_RUNTIME_HAS_LIBRARY FALSE)
  else()
    if(_nv_rt_lib_path MATCHES "\\.(dylib|so|dll)$")
      set(_nv_rt_lib_kind SHARED)
    else()
      set(_nv_rt_lib_kind STATIC)
    endif()
    add_library(nv_runtime ${_nv_rt_lib_kind} IMPORTED GLOBAL)
    add_library(nv::runtime ALIAS nv_runtime)
    add_library(nativeview::runtime ALIAS nv_runtime)
    if(_nv_rt_is_multiconfig)
      set_target_properties(nv_runtime PROPERTIES
        IMPORTED_CONFIGURATIONS "DEBUG;RELEASE;RELWITHDEBINFO;MINSIZEREL"
        IMPORTED_LOCATION_DEBUG "${_nv_rt_debug_path}"
        IMPORTED_LOCATION_RELEASE "${_nv_rt_release_path}"
        IMPORTED_LOCATION_RELWITHDEBINFO "${_nv_rt_release_path}"
        IMPORTED_LOCATION_MINSIZEREL "${_nv_rt_release_path}"
        INTERFACE_INCLUDE_DIRECTORIES "$<BUILD_INTERFACE:${_nv_rt_repo_root}/packages/core/host-cxx/include>"
      )
    else()
      set_target_properties(nv_runtime PROPERTIES
        IMPORTED_LOCATION "${_nv_rt_lib_path}"
        INTERFACE_INCLUDE_DIRECTORIES "$<BUILD_INTERFACE:${_nv_rt_repo_root}/packages/core/host-cxx/include>"
      )
    endif()
    if(TARGET nv_runtime_cargo_build)
      add_dependencies(nv_runtime nv_runtime_cargo_build)
    endif()
    set_property(GLOBAL PROPERTY NV_RUNTIME_HAS_LIBRARY TRUE)
    if(_nv_rt_is_prebuilt)
      set_property(GLOBAL PROPERTY NV_RUNTIME_PREBUILT_FILE "${_nv_rt_lib_path}")
    endif()
  endif()

  if(NV_STATIC_APP)
    set_property(TARGET nv_runtime APPEND PROPERTY INTERFACE_COMPILE_DEFINITIONS "NV_STATIC_APP=1")
  endif()

  # Per-platform native static libs matching `cargo rustc -p nativeview-runtime --lib --crate-type staticlib -- --print native-static-libs`.
  if(_nv_rt_headers_only OR _nv_rt_lib_kind STREQUAL "STATIC")
    if(APPLE)
      set_property(TARGET nv_runtime APPEND PROPERTY INTERFACE_LINK_LIBRARIES
        "-framework Security"
        "-framework CoreFoundation"
        iconv
      )
    elseif(ANDROID)
      # Android NDK integrates pthreads into bionic libc; passing `-lpthread` fails linking.
      set_property(TARGET nv_runtime APPEND PROPERTY INTERFACE_LINK_LIBRARIES
        log
        dl
        m
      )
    elseif(WIN32)
      set_property(TARGET nv_runtime APPEND PROPERTY INTERFACE_LINK_LIBRARIES
        ws2_32
        bcrypt
        userenv
        ntdll
        crypt32
        secur32
        ncrypt
        advapi32
      )
    elseif(UNIX)
      set_property(TARGET nv_runtime APPEND PROPERTY INTERFACE_LINK_LIBRARIES
        pthread
        dl
        m
      )
    endif()
  endif()
endif()

# Shared dynamic runtime target (`nv::runtime_shared` -> `libnv_runtime.{dylib,so,dll}` built from
# `nativeview-runtime-cdylib`). Linking host shells and per-module `impl = "rust"` libraries
# dynamically against `nv::runtime_shared` keeps a single `DirectHostRegistry` and zero runtime
# duplication per app.
function(nv_ensure_runtime_shared)
  if(TARGET nv_runtime_shared)
    return()
  endif()

  get_filename_component(_repo_root "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/../.." ABSOLUTE)
  set(NV_RUNTIME_SHARED_PREBUILT_LIB "" CACHE FILEPATH "Optional prebuilt libnv_runtime shared library path")
  set(NV_RUNTIME_SHARED_PREBUILT_IMPLIB "" CACHE FILEPATH "Optional prebuilt nv_runtime import library path (Windows)")

  if(WIN32)
    set(_lib_name "nv_runtime.dll")
    if(MSVC)
      set(_implib_name "nv_runtime.dll.lib")
    else()
      set(_implib_name "libnv_runtime.dll.a")
    endif()
  elseif(APPLE)
    set(_lib_name "libnv_runtime.dylib")
  else()
    set(_lib_name "libnv_runtime.so")
  endif()

  set(_is_multiconfig FALSE)
  set(_lib_path "")
  set(_implib_path "")

  if(NV_RUNTIME_SHARED_PREBUILT_LIB)
    if(NOT EXISTS "${NV_RUNTIME_SHARED_PREBUILT_LIB}")
      message(FATAL_ERROR "NvRuntime.cmake: NV_RUNTIME_SHARED_PREBUILT_LIB does not exist: '${NV_RUNTIME_SHARED_PREBUILT_LIB}'")
    endif()
    set(_lib_path "${NV_RUNTIME_SHARED_PREBUILT_LIB}")
    if(WIN32)
      set(_implib_path "${NV_RUNTIME_SHARED_PREBUILT_IMPLIB}")
    endif()
  else()
    find_program(_cargo_bin cargo
      HINTS "$ENV{CARGO_HOME}/bin" "$ENV{HOME}/.cargo/bin" "$ENV{USERPROFILE}/.cargo/bin" REQUIRED)

    if(DEFINED ENV{CARGO_TARGET_DIR} AND NOT "$ENV{CARGO_TARGET_DIR}" STREQUAL "")
      set(_target_dir "$ENV{CARGO_TARGET_DIR}")
    else()
      set(_target_dir "${_repo_root}/target")
    endif()

    set(_cargo_args build --locked -p nativeview-runtime-cdylib)
    nv_resolve_cargo_target(_cargo_target "${NV_RUNTIME_CARGO_TARGET}")

    set(_cargo_env)
    if(_cargo_target)
      list(APPEND _cargo_args --target "${_cargo_target}")
      set(_target_prefix "${_target_dir}/${_cargo_target}")
      nv_resolve_cargo_env("${_cargo_target}" _cargo_env)
    else()
      set(_target_prefix "${_target_dir}")
    endif()

    if(_cargo_env)
      set(_cargo_cmd "${CMAKE_COMMAND}" -E env ${_cargo_env} "${_cargo_bin}")
    else()
      set(_cargo_cmd "${_cargo_bin}")
    endif()

    if("${NV_RUNTIME_PROFILE}" STREQUAL "" AND CMAKE_CONFIGURATION_TYPES)
      set(_is_multiconfig TRUE)
      set(_debug_path "${_target_prefix}/debug/${_lib_name}")
      set(_release_path "${_target_prefix}/release/${_lib_name}")
      set(_byproducts "${_debug_path}" "${_release_path}")
      if(WIN32)
        set(_debug_implib "${_target_prefix}/debug/${_implib_name}")
        set(_release_implib "${_target_prefix}/release/${_implib_name}")
        list(APPEND _byproducts "${_debug_implib}" "${_release_implib}")
      endif()
      set(_mc_args ${_cargo_args} $<$<NOT:$<CONFIG:Debug>>:--release>)
      add_custom_target(nv_runtime_shared_cargo_build
        COMMAND ${_cargo_cmd} ${_mc_args}
        WORKING_DIRECTORY "${_repo_root}"
        BYPRODUCTS ${_byproducts}
        COMMENT "Building nativeview-runtime-cdylib (${_lib_name}, $<CONFIG>)"
        COMMAND_EXPAND_LISTS
        VERBATIM
      )
    else()
      if("${NV_RUNTIME_PROFILE}" STREQUAL "")
        string(TOLOWER "${CMAKE_BUILD_TYPE}" _bt)
        if(_bt STREQUAL "release" OR _bt STREQUAL "relwithdebinfo" OR _bt STREQUAL "minsizerel")
          set(_profile "release")
        else()
          set(_profile "debug")
        endif()
      else()
        string(TOLOWER "${NV_RUNTIME_PROFILE}" _profile)
      endif()
      if(_profile STREQUAL "release")
        list(APPEND _cargo_args --release)
      endif()
      set(_lib_path "${_target_prefix}/${_profile}/${_lib_name}")
      set(_byproducts "${_lib_path}")
      if(WIN32)
        set(_implib_path "${_target_prefix}/${_profile}/${_implib_name}")
        list(APPEND _byproducts "${_implib_path}")
      endif()
      add_custom_target(nv_runtime_shared_cargo_build
        COMMAND ${_cargo_cmd} ${_cargo_args}
        WORKING_DIRECTORY "${_repo_root}"
        BYPRODUCTS ${_byproducts}
        COMMENT "Building nativeview-runtime-cdylib (${_lib_name}, ${_profile})"
        COMMAND_EXPAND_LISTS
        VERBATIM
      )
    endif()
  endif()

  add_library(nv_runtime_shared SHARED IMPORTED GLOBAL)
  add_library(nv::runtime_shared ALIAS nv_runtime_shared)
  add_library(nativeview::runtime_shared ALIAS nv_runtime_shared)
  if(TARGET nv_runtime_shared_cargo_build)
    add_dependencies(nv_runtime_shared nv_runtime_shared_cargo_build)
  endif()
  if(_is_multiconfig)
    set_target_properties(nv_runtime_shared PROPERTIES
      IMPORTED_CONFIGURATIONS "DEBUG;RELEASE;RELWITHDEBINFO;MINSIZEREL"
      IMPORTED_LOCATION_DEBUG "${_debug_path}"
      IMPORTED_LOCATION_RELEASE "${_release_path}"
      IMPORTED_LOCATION_RELWITHDEBINFO "${_release_path}"
      IMPORTED_LOCATION_MINSIZEREL "${_release_path}"
      INTERFACE_INCLUDE_DIRECTORIES "$<BUILD_INTERFACE:${_repo_root}/packages/core/host-cxx/include>"
    )
    if(WIN32)
      set_target_properties(nv_runtime_shared PROPERTIES
        IMPORTED_IMPLIB_DEBUG "${_debug_implib}"
        IMPORTED_IMPLIB_RELEASE "${_release_implib}"
        IMPORTED_IMPLIB_RELWITHDEBINFO "${_release_implib}"
        IMPORTED_IMPLIB_MINSIZEREL "${_release_implib}"
      )
    endif()
  else()
    set_target_properties(nv_runtime_shared PROPERTIES
      IMPORTED_LOCATION "${_lib_path}"
      INTERFACE_INCLUDE_DIRECTORIES "$<BUILD_INTERFACE:${_repo_root}/packages/core/host-cxx/include>"
    )
    if(WIN32 AND _implib_path)
      set_target_properties(nv_runtime_shared PROPERTIES IMPORTED_IMPLIB "${_implib_path}")
    endif()
  endif()
  if(APPLE)
    # The library does not exist yet at configure time, so CMake cannot read its `@rpath` install name
    # and would leave its directory out of the run path of what links it.
    set_target_properties(nv_runtime_shared PROPERTIES IMPORTED_SONAME "@rpath/${_lib_name}")
  endif()
endfunction()
