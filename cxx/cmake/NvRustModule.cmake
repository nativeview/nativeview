# Shared CMake helper for building per-module `impl = "rust"` dynamic libraries
# (`libnativeview_<cap>.{dylib,so,dll}`) linked dynamically against the single shared
# `nv::runtime_shared` (`libnv_runtime.{dylib,so,dll}`).
#
# Usage:
#   include("${NV_REPO_ROOT}/cxx/cmake/NvRustModule.cmake")
#   nv_add_rust_module(
#     TARGET nv_storage_lib
#     ALIAS nv::storage_lib
#     PACKAGE nativeview-storage
#     LIB_STEM nativeview_storage
#   )
#   target_link_libraries(my_app PRIVATE nv_storage_cxx nv::storage_lib nv::runtime_shared)
#
# Each module library auto-registers its service on `libnv_runtime`'s router at library load time
# via `nativeview_abi::export_rust_module_runtime!`, duplicating zero runtime or transport code.

include_guard(GLOBAL)

include("${CMAKE_CURRENT_LIST_DIR}/NvCargoEnv.cmake")
include("${CMAKE_CURRENT_LIST_DIR}/NvRuntime.cmake")

function(nv_add_rust_module)
  cmake_parse_arguments(ARG "" "TARGET;ALIAS;PACKAGE;LIB_STEM;PREBUILT_LIB;PREBUILT_IMPLIB;FEATURES" "" ${ARGN})
  if(NOT ARG_TARGET OR NOT ARG_PACKAGE OR NOT ARG_LIB_STEM)
    message(FATAL_ERROR "nv_add_rust_module: TARGET, PACKAGE, and LIB_STEM are required")
  endif()
  if(TARGET "${ARG_TARGET}")
    return()
  endif()

  get_filename_component(_repo_root "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/../.." ABSOLUTE)
  nv_ensure_runtime_shared()

  if(WIN32)
    set(_lib_name "${ARG_LIB_STEM}.dll")
    if(MSVC)
      set(_implib_name "${ARG_LIB_STEM}.dll.lib")
    else()
      set(_implib_name "lib${ARG_LIB_STEM}.dll.a")
    endif()
  elseif(APPLE)
    set(_lib_name "lib${ARG_LIB_STEM}.dylib")
  else()
    set(_lib_name "lib${ARG_LIB_STEM}.so")
  endif()

  set(_is_multiconfig FALSE)
  set(_lib_path "")
  set(_implib_path "")

  if(ARG_PREBUILT_LIB)
    if(NOT EXISTS "${ARG_PREBUILT_LIB}")
      message(FATAL_ERROR "nv_add_rust_module(${ARG_TARGET}): PREBUILT_LIB does not exist: '${ARG_PREBUILT_LIB}'")
    endif()
    set(_lib_path "${ARG_PREBUILT_LIB}")
    if(WIN32)
      set(_implib_path "${ARG_PREBUILT_IMPLIB}")
    endif()
  else()
    find_program(_cargo_bin cargo
      HINTS "$ENV{CARGO_HOME}/bin" "$ENV{HOME}/.cargo/bin" "$ENV{USERPROFILE}/.cargo/bin" REQUIRED)

    if(DEFINED ENV{CARGO_TARGET_DIR} AND NOT "$ENV{CARGO_TARGET_DIR}" STREQUAL "")
      set(_target_dir "$ENV{CARGO_TARGET_DIR}")
    else()
      set(_target_dir "${_repo_root}/target")
    endif()

    set(_features "cdylib")
    if(ARG_FEATURES)
      set(_features "cdylib,${ARG_FEATURES}")
    endif()

    set(_cargo_args rustc --locked -p "${ARG_PACKAGE}" --features "${_features}" --lib --crate-type cdylib)
    nv_resolve_cargo_target(_cargo_target "${NV_RUNTIME_CARGO_TARGET}")

    set(_cargo_env "NV_BUILD_RUST_MODULE=1")
    if(_cargo_target)
      list(APPEND _cargo_args --target "${_cargo_target}")
      set(_target_prefix "${_target_dir}/${_cargo_target}")
      nv_resolve_cargo_env("${_cargo_target}" _target_env)
      list(APPEND _cargo_env ${_target_env})
    else()
      set(_target_prefix "${_target_dir}")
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
      add_custom_target("${ARG_TARGET}_cargo_build"
        COMMAND "${CMAKE_COMMAND}" -E env ${_cargo_env} "${_cargo_bin}" ${_mc_args}
        WORKING_DIRECTORY "${_repo_root}"
        BYPRODUCTS ${_byproducts}
        COMMENT "Building ${ARG_PACKAGE} shared module (${_lib_name}, $<CONFIG>)"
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
      add_custom_target("${ARG_TARGET}_cargo_build"
        COMMAND "${CMAKE_COMMAND}" -E env ${_cargo_env} "NV_RUNTIME_LIB_DIR=${_target_prefix}/${_profile}" "${_cargo_bin}" ${_cargo_args}
        WORKING_DIRECTORY "${_repo_root}"
        BYPRODUCTS ${_byproducts}
        COMMENT "Building ${ARG_PACKAGE} shared module (${_lib_name}, ${_profile})"
        COMMAND_EXPAND_LISTS
        VERBATIM
      )
    endif()
    if(TARGET nv_runtime_shared_cargo_build)
      add_dependencies("${ARG_TARGET}_cargo_build" nv_runtime_shared_cargo_build)
    endif()
  endif()

  add_library("${ARG_TARGET}" SHARED IMPORTED GLOBAL)
  if(ARG_ALIAS)
    add_library("${ARG_ALIAS}" ALIAS "${ARG_TARGET}")
  endif()
  if(TARGET "${ARG_TARGET}_cargo_build")
    add_dependencies("${ARG_TARGET}" "${ARG_TARGET}_cargo_build")
  endif()

  if(_is_multiconfig)
    set_target_properties("${ARG_TARGET}" PROPERTIES
      IMPORTED_CONFIGURATIONS "DEBUG;RELEASE;RELWITHDEBINFO;MINSIZEREL"
      IMPORTED_LOCATION_DEBUG "${_debug_path}"
      IMPORTED_LOCATION_RELEASE "${_release_path}"
      IMPORTED_LOCATION_RELWITHDEBINFO "${_release_path}"
      IMPORTED_LOCATION_MINSIZEREL "${_release_path}"
      INTERFACE_LINK_LIBRARIES "nv::runtime_shared"
    )
    if(WIN32)
      set_target_properties("${ARG_TARGET}" PROPERTIES
        IMPORTED_IMPLIB_DEBUG "${_debug_implib}"
        IMPORTED_IMPLIB_RELEASE "${_release_implib}"
        IMPORTED_IMPLIB_RELWITHDEBINFO "${_release_implib}"
        IMPORTED_IMPLIB_MINSIZEREL "${_release_implib}"
      )
    endif()
  else()
    set_target_properties("${ARG_TARGET}" PROPERTIES
      IMPORTED_LOCATION "${_lib_path}"
      INTERFACE_LINK_LIBRARIES "nv::runtime_shared"
    )
    if(WIN32 AND _implib_path)
      set_target_properties("${ARG_TARGET}" PROPERTIES IMPORTED_IMPLIB "${_implib_path}")
    endif()
  endif()
  if(APPLE)
    # The library does not exist yet at configure time, so CMake cannot read its `@rpath` install name
    # and would leave its directory out of the run path of what links it.
    set_target_properties("${ARG_TARGET}" PROPERTIES IMPORTED_SONAME "@rpath/${_lib_name}")
  endif()
endfunction()
