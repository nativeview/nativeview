# Shared CMake helper exposing `nv::updater_cabi` (`libnativeview_updater` cdylib on desktop
# or staticlib on iOS to comply with Apple TN2435, or prebuilt via `NV_UPDATER_RUST_LIB`) so
# native host shells (`macos-shell`, `ios-shell`, `windows-shell`, `gtk-shell`, `qt-shell`) link
# `nv_updater_*` cleanly without unsupported embedded dylibs on iOS.
include_guard(GLOBAL)

if(NOT TARGET nv_updater_cabi)
  get_filename_component(_nv_upd_repo_root "${CMAKE_CURRENT_LIST_DIR}/../../../.." ABSOLUTE)
  include("${_nv_upd_repo_root}/cxx/cmake/NvCargoEnv.cmake")

  set(NV_UPDATER_RUST_LIB "" CACHE FILEPATH "Optional path to prebuilt libnativeview_updater static/shared library")
  set(NV_UPDATER_PREBUILT_IMPLIB "" CACHE FILEPATH "Optional prebuilt nativeview_updater import library path (Windows)")

  set(_nv_upd_is_ios FALSE)
  if(CMAKE_SYSTEM_NAME STREQUAL "iOS" OR "${NV_RUNTIME_CARGO_TARGET}" MATCHES "-ios")
    set(_nv_upd_is_ios TRUE)
  endif()

  if(_nv_upd_is_ios)
    set(_nv_upd_lib_name "libnativeview_updater.a")
  elseif(WIN32)
    set(_nv_upd_lib_name "nativeview_updater.dll")
    if(MSVC)
      set(_nv_upd_implib_name "nativeview_updater.dll.lib")
    else()
      set(_nv_upd_implib_name "libnativeview_updater.dll.a")
    endif()
  elseif(APPLE)
    set(_nv_upd_lib_name "libnativeview_updater.dylib")
  else()
    set(_nv_upd_lib_name "libnativeview_updater.so")
  endif()

  set(_nv_upd_is_multiconfig FALSE)
  set(_nv_upd_headers_only FALSE)
  set(_nv_upd_is_static ${_nv_upd_is_ios})
  if(NV_UPDATER_RUST_LIB)
    if(NOT EXISTS "${NV_UPDATER_RUST_LIB}")
      message(FATAL_ERROR "NvUpdaterCAbi.cmake: NV_UPDATER_RUST_LIB does not exist: '${NV_UPDATER_RUST_LIB}'")
    endif()
    set(_nv_upd_lib_path "${NV_UPDATER_RUST_LIB}")
    if(NV_UPDATER_RUST_LIB MATCHES "\\.(a|lib)$")
      set(_nv_upd_is_static TRUE)
    else()
      set(_nv_upd_is_static FALSE)
      if(WIN32 AND NV_UPDATER_PREBUILT_IMPLIB)
        set(_nv_upd_implib_path "${NV_UPDATER_PREBUILT_IMPLIB}")
      endif()
    endif()
  elseif(NV_RUNTIME_SKIP_CARGO)
    set(_nv_upd_headers_only TRUE)
  else()
    find_program(_nv_upd_cargo_bin cargo
      HINTS "$ENV{CARGO_HOME}/bin" "$ENV{HOME}/.cargo/bin" "$ENV{USERPROFILE}/.cargo/bin")
    if(NOT _nv_upd_cargo_bin)
      message(FATAL_ERROR
        "NvUpdaterCAbi.cmake: 'cargo' was not found. Install Rust/Cargo or pass -DNV_UPDATER_RUST_LIB=...")
    endif()
    if(DEFINED ENV{CARGO_TARGET_DIR} AND NOT "$ENV{CARGO_TARGET_DIR}" STREQUAL "")
      set(_nv_upd_target_dir "$ENV{CARGO_TARGET_DIR}")
    else()
      set(_nv_upd_target_dir "${_nv_upd_repo_root}/target")
    endif()

    if(_nv_upd_is_static)
      set(_nv_upd_crate_type staticlib)
    else()
      set(_nv_upd_crate_type cdylib)
    endif()
    set(_nv_upd_cargo_args rustc --locked -p nativeview-updater --features cdylib,cabi --lib --crate-type ${_nv_upd_crate_type})
    nv_resolve_cargo_target(_nv_upd_cargo_target "${NV_RUNTIME_CARGO_TARGET}")
    set(_nv_upd_cargo_env)
    if(_nv_upd_cargo_target)
      list(APPEND _nv_upd_cargo_args --target "${_nv_upd_cargo_target}")
      set(_nv_upd_target_prefix "${_nv_upd_target_dir}/${_nv_upd_cargo_target}")
      nv_resolve_cargo_env("${_nv_upd_cargo_target}" _nv_upd_cargo_env)
    else()
      set(_nv_upd_target_prefix "${_nv_upd_target_dir}")
    endif()

    set(_nv_upd_rustc_args)
    if(NOT _nv_upd_is_static)
      if(ANDROID OR _nv_upd_cargo_target MATCHES "-android")
        list(APPEND _nv_upd_rustc_args -C link-arg=-Wl,-soname,libnativeview_updater.so)
      elseif(APPLE)
        list(APPEND _nv_upd_rustc_args -C link-arg=-Wl,-install_name,@rpath/libnativeview_updater.dylib)
      elseif(UNIX)
        list(APPEND _nv_upd_rustc_args -C link-arg=-Wl,-soname,libnativeview_updater.so)
      endif()
    endif()

    if(_nv_upd_cargo_env)
      set(_nv_upd_cargo_cmd "${CMAKE_COMMAND}" -E env ${_nv_upd_cargo_env} "${_nv_upd_cargo_bin}")
    else()
      set(_nv_upd_cargo_cmd "${_nv_upd_cargo_bin}")
    endif()

    if("${NV_RUNTIME_PROFILE}" STREQUAL "" AND CMAKE_CONFIGURATION_TYPES)
      set(_nv_upd_is_multiconfig TRUE)
      set(_nv_upd_debug_path "${_nv_upd_target_prefix}/debug/${_nv_upd_lib_name}")
      set(_nv_upd_release_path "${_nv_upd_target_prefix}/release/${_nv_upd_lib_name}")
      set(_nv_upd_byproducts "${_nv_upd_debug_path}" "${_nv_upd_release_path}")
      if(WIN32 AND NOT _nv_upd_is_static)
        set(_nv_upd_debug_implib "${_nv_upd_target_prefix}/debug/${_nv_upd_implib_name}")
        set(_nv_upd_release_implib "${_nv_upd_target_prefix}/release/${_nv_upd_implib_name}")
        list(APPEND _nv_upd_byproducts "${_nv_upd_debug_implib}" "${_nv_upd_release_implib}")
      endif()
      set(_nv_upd_mc_args ${_nv_upd_cargo_args} $<$<NOT:$<CONFIG:Debug>>:--release>)
      if(_nv_upd_rustc_args)
        list(APPEND _nv_upd_mc_args -- ${_nv_upd_rustc_args})
      endif()
      add_custom_target(nv_updater_cargo_build
        COMMAND ${_nv_upd_cargo_cmd} ${_nv_upd_mc_args}
        WORKING_DIRECTORY "${_nv_upd_repo_root}"
        BYPRODUCTS ${_nv_upd_byproducts}
        COMMENT "Building nativeview-updater ${_nv_upd_crate_type} ($<CONFIG>)"
        COMMAND_EXPAND_LISTS
        VERBATIM)
    else()
      if("${NV_RUNTIME_PROFILE}" STREQUAL "")
        string(TOLOWER "${CMAKE_BUILD_TYPE}" _nv_upd_bt)
        if(_nv_upd_bt STREQUAL "release" OR _nv_upd_bt STREQUAL "relwithdebinfo" OR _nv_upd_bt STREQUAL "minsizerel")
          set(_nv_upd_profile "release")
        else()
          set(_nv_upd_profile "debug")
        endif()
      else()
        string(TOLOWER "${NV_RUNTIME_PROFILE}" _nv_upd_profile)
      endif()
      if(_nv_upd_profile STREQUAL "release")
        list(APPEND _nv_upd_cargo_args --release)
      endif()
      if(_nv_upd_rustc_args)
        list(APPEND _nv_upd_cargo_args -- ${_nv_upd_rustc_args})
      endif()
      set(_nv_upd_lib_path "${_nv_upd_target_prefix}/${_nv_upd_profile}/${_nv_upd_lib_name}")
      set(_nv_upd_byproducts "${_nv_upd_lib_path}")
      if(WIN32 AND NOT _nv_upd_is_static)
        set(_nv_upd_implib_path "${_nv_upd_target_prefix}/${_nv_upd_profile}/${_nv_upd_implib_name}")
        list(APPEND _nv_upd_byproducts "${_nv_upd_implib_path}")
      endif()
      add_custom_target(nv_updater_cargo_build
        COMMAND ${_nv_upd_cargo_cmd} ${_nv_upd_cargo_args}
        WORKING_DIRECTORY "${_nv_upd_repo_root}"
        BYPRODUCTS ${_nv_upd_byproducts}
        COMMENT "Building nativeview-updater ${_nv_upd_crate_type} (${_nv_upd_profile})"
        COMMAND_EXPAND_LISTS
        VERBATIM)
    endif()
  endif()

  if(_nv_upd_headers_only)
    add_library(nv_updater_cabi INTERFACE)
    add_library(nv::updater_cabi ALIAS nv_updater_cabi)
  elseif(_nv_upd_is_static)
    add_library(nv_updater_cabi STATIC IMPORTED GLOBAL)
    add_library(nv::updater_cabi ALIAS nv_updater_cabi)
    if(_nv_upd_is_multiconfig)
      set_target_properties(nv_updater_cabi PROPERTIES
        IMPORTED_CONFIGURATIONS "DEBUG;RELEASE;RELWITHDEBINFO;MINSIZEREL"
        IMPORTED_LOCATION_DEBUG "${_nv_upd_debug_path}"
        IMPORTED_LOCATION_RELEASE "${_nv_upd_release_path}"
        IMPORTED_LOCATION_RELWITHDEBINFO "${_nv_upd_release_path}"
        IMPORTED_LOCATION_MINSIZEREL "${_nv_upd_release_path}")
    else()
      set_target_properties(nv_updater_cabi PROPERTIES IMPORTED_LOCATION "${_nv_upd_lib_path}")
    endif()
    if(APPLE)
      set_target_properties(nv_updater_cabi PROPERTIES
        INTERFACE_LINK_LIBRARIES "-framework Security;-framework Foundation")
    endif()
    if(TARGET nv_updater_cargo_build)
      add_dependencies(nv_updater_cabi nv_updater_cargo_build)
    endif()
  else()
    add_library(nv_updater_cabi SHARED IMPORTED GLOBAL)
    add_library(nv::updater_cabi ALIAS nv_updater_cabi)
    if(_nv_upd_is_multiconfig)
      set_target_properties(nv_updater_cabi PROPERTIES
        IMPORTED_CONFIGURATIONS "DEBUG;RELEASE;RELWITHDEBINFO;MINSIZEREL"
        IMPORTED_LOCATION_DEBUG "${_nv_upd_debug_path}"
        IMPORTED_LOCATION_RELEASE "${_nv_upd_release_path}"
        IMPORTED_LOCATION_RELWITHDEBINFO "${_nv_upd_release_path}"
        IMPORTED_LOCATION_MINSIZEREL "${_nv_upd_release_path}")
      if(WIN32)
        set_target_properties(nv_updater_cabi PROPERTIES
          IMPORTED_IMPLIB_DEBUG "${_nv_upd_debug_implib}"
          IMPORTED_IMPLIB_RELEASE "${_nv_upd_release_implib}"
          IMPORTED_IMPLIB_RELWITHDEBINFO "${_nv_upd_release_implib}"
          IMPORTED_IMPLIB_MINSIZEREL "${_nv_upd_release_implib}")
      endif()
    else()
      set_target_properties(nv_updater_cabi PROPERTIES IMPORTED_LOCATION "${_nv_upd_lib_path}")
      if(WIN32 AND _nv_upd_implib_path)
        set_target_properties(nv_updater_cabi PROPERTIES IMPORTED_IMPLIB "${_nv_upd_implib_path}")
      endif()
    endif()
    if(APPLE)
      set_target_properties(nv_updater_cabi PROPERTIES
        IMPORTED_SONAME "@rpath/libnativeview_updater.dylib"
        INTERFACE_LINK_OPTIONS "LINKER:-rpath,@loader_path")
    elseif(UNIX AND NOT ANDROID)
      set_target_properties(nv_updater_cabi PROPERTIES
        IMPORTED_SONAME "libnativeview_updater.so"
        INTERFACE_LINK_OPTIONS "LINKER:-rpath,$ORIGIN:$ORIGIN/usr/lib")
    endif()
    if(TARGET nv_updater_cargo_build)
      add_dependencies(nv_updater_cabi nv_updater_cargo_build)
    endif()
  endif()

  function(nv_updater_apply_linux_rpath target)
    if(UNIX AND NOT APPLE AND NOT ANDROID AND TARGET "${target}")
      set_property(TARGET "${target}" APPEND PROPERTY BUILD_RPATH "$ORIGIN:$ORIGIN/usr/lib")
      set_property(TARGET "${target}" APPEND PROPERTY INSTALL_RPATH "$ORIGIN:$ORIGIN/usr/lib")
    endif()
  endfunction()
endif()
