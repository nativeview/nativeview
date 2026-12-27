# Shared CMake helper exposing `nv::ota_guest_cabi` (`libnativeview_guest_wasm` cdylib on desktop
# or staticlib on iOS to comply with Apple TN2435, or prebuilt via `NV_OTA_GUEST_RUST_LIB`) so
# native host shells (`macos-shell`, `ios-shell`, `windows-shell`, `gtk-shell`, `qt-shell`) link
# `nv_ota_guest_open_interface` directly and consume `<nv/guest_wasm/ota_bridge.h>`.
include_guard(GLOBAL)

if(NOT TARGET nv_ota_guest_cabi)
  get_filename_component(_nv_ota_repo_root "${CMAKE_CURRENT_LIST_DIR}/../../../.." ABSOLUTE)
  set(_nv_ota_include_dir "${CMAKE_CURRENT_LIST_DIR}/include")
  include("${_nv_ota_repo_root}/cxx/cmake/NvCargoEnv.cmake")

  set(NV_OTA_GUEST_RUST_LIB "" CACHE FILEPATH "Optional path to prebuilt libnativeview_guest_wasm static/shared library")
  set(NV_OTA_GUEST_PREBUILT_IMPLIB "" CACHE FILEPATH "Optional prebuilt nativeview_guest_wasm import library path (Windows)")

  set(_nv_ota_is_ios FALSE)
  if(CMAKE_SYSTEM_NAME STREQUAL "iOS" OR "${NV_RUNTIME_CARGO_TARGET}" MATCHES "-ios")
    set(_nv_ota_is_ios TRUE)
  endif()

  if(_nv_ota_is_ios)
    set(_nv_ota_lib_name "libnativeview_guest_wasm.a")
  elseif(WIN32)
    set(_nv_ota_lib_name "nativeview_guest_wasm.dll")
    if(MSVC)
      set(_nv_ota_implib_name "nativeview_guest_wasm.dll.lib")
    else()
      set(_nv_ota_implib_name "libnativeview_guest_wasm.dll.a")
    endif()
  elseif(APPLE)
    set(_nv_ota_lib_name "libnativeview_guest_wasm.dylib")
  else()
    set(_nv_ota_lib_name "libnativeview_guest_wasm.so")
  endif()

  set(_nv_ota_is_multiconfig FALSE)
  set(_nv_ota_headers_only FALSE)
  set(_nv_ota_is_static ${_nv_ota_is_ios})
  if(NV_OTA_GUEST_RUST_LIB)
    if(NOT EXISTS "${NV_OTA_GUEST_RUST_LIB}")
      message(FATAL_ERROR "NvOtaGuest.cmake: NV_OTA_GUEST_RUST_LIB does not exist: '${NV_OTA_GUEST_RUST_LIB}'")
    endif()
    set(_nv_ota_lib_path "${NV_OTA_GUEST_RUST_LIB}")
    if(NV_OTA_GUEST_RUST_LIB MATCHES "\\.(a|lib)$")
      set(_nv_ota_is_static TRUE)
    else()
      set(_nv_ota_is_static FALSE)
      if(WIN32 AND NV_OTA_GUEST_PREBUILT_IMPLIB)
        set(_nv_ota_implib_path "${NV_OTA_GUEST_PREBUILT_IMPLIB}")
      endif()
    endif()
  elseif(NV_RUNTIME_SKIP_CARGO)
    set(_nv_ota_headers_only TRUE)
  else()
    find_program(_nv_ota_cargo_bin cargo
      HINTS "$ENV{CARGO_HOME}/bin" "$ENV{HOME}/.cargo/bin" "$ENV{USERPROFILE}/.cargo/bin")
    if(NOT _nv_ota_cargo_bin)
      message(FATAL_ERROR
        "NvOtaGuest.cmake: 'cargo' was not found. Install Rust/Cargo or pass -DNV_OTA_GUEST_RUST_LIB=...")
    endif()
    if(DEFINED ENV{CARGO_TARGET_DIR} AND NOT "$ENV{CARGO_TARGET_DIR}" STREQUAL "")
      set(_nv_ota_target_dir "$ENV{CARGO_TARGET_DIR}")
    else()
      set(_nv_ota_target_dir "${_nv_ota_repo_root}/target")
    endif()

    if(_nv_ota_is_static)
      set(_nv_ota_crate_type staticlib)
    else()
      set(_nv_ota_crate_type cdylib)
    endif()
    set(_nv_ota_cargo_args rustc --locked -p nativeview-guest-wasm --no-default-features --features engine-wasmi --lib --crate-type ${_nv_ota_crate_type})
    nv_resolve_cargo_target(_nv_ota_cargo_target "${NV_RUNTIME_CARGO_TARGET}")
    set(_nv_ota_cargo_env)
    if(_nv_ota_cargo_target)
      list(APPEND _nv_ota_cargo_args --target "${_nv_ota_cargo_target}")
      set(_nv_ota_target_prefix "${_nv_ota_target_dir}/${_nv_ota_cargo_target}")
      nv_resolve_cargo_env("${_nv_ota_cargo_target}" _nv_ota_cargo_env)
    else()
      set(_nv_ota_target_prefix "${_nv_ota_target_dir}")
    endif()

    set(_nv_ota_rustc_args)
    if(NOT _nv_ota_is_static)
      if(ANDROID OR _nv_ota_cargo_target MATCHES "-android")
        list(APPEND _nv_ota_rustc_args -C link-arg=-Wl,-soname,libnativeview_guest_wasm.so)
      elseif(APPLE)
        list(APPEND _nv_ota_rustc_args -C link-arg=-Wl,-install_name,@rpath/libnativeview_guest_wasm.dylib)
      elseif(UNIX)
        list(APPEND _nv_ota_rustc_args -C link-arg=-Wl,-soname,libnativeview_guest_wasm.so)
      endif()
    endif()

    if(_nv_ota_cargo_env)
      set(_nv_ota_cargo_cmd "${CMAKE_COMMAND}" -E env ${_nv_ota_cargo_env} "${_nv_ota_cargo_bin}")
    else()
      set(_nv_ota_cargo_cmd "${_nv_ota_cargo_bin}")
    endif()

    if("${NV_RUNTIME_PROFILE}" STREQUAL "" AND CMAKE_CONFIGURATION_TYPES)
      set(_nv_ota_is_multiconfig TRUE)
      set(_nv_ota_debug_path "${_nv_ota_target_prefix}/debug/${_nv_ota_lib_name}")
      set(_nv_ota_release_path "${_nv_ota_target_prefix}/release/${_nv_ota_lib_name}")
      set(_nv_ota_byproducts "${_nv_ota_debug_path}" "${_nv_ota_release_path}")
      if(WIN32 AND NOT _nv_ota_is_static)
        set(_nv_ota_debug_implib "${_nv_ota_target_prefix}/debug/${_nv_ota_implib_name}")
        set(_nv_ota_release_implib "${_nv_ota_target_prefix}/release/${_nv_ota_implib_name}")
        list(APPEND _nv_ota_byproducts "${_nv_ota_debug_implib}" "${_nv_ota_release_implib}")
      endif()
      set(_nv_ota_mc_args ${_nv_ota_cargo_args} $<$<NOT:$<CONFIG:Debug>>:--release>)
      if(_nv_ota_rustc_args)
        list(APPEND _nv_ota_mc_args -- ${_nv_ota_rustc_args})
      endif()
      add_custom_target(nv_ota_guest_cargo_build
        COMMAND ${_nv_ota_cargo_cmd} ${_nv_ota_mc_args}
        WORKING_DIRECTORY "${_nv_ota_repo_root}"
        BYPRODUCTS ${_nv_ota_byproducts}
        COMMENT "Building nativeview-guest-wasm ${_nv_ota_crate_type} ($<CONFIG>)"
        COMMAND_EXPAND_LISTS
        VERBATIM)
    else()
      if("${NV_RUNTIME_PROFILE}" STREQUAL "")
        string(TOLOWER "${CMAKE_BUILD_TYPE}" _nv_ota_bt)
        if(_nv_ota_bt STREQUAL "release" OR _nv_ota_bt STREQUAL "relwithdebinfo" OR _nv_ota_bt STREQUAL "minsizerel")
          set(_nv_ota_profile "release")
        else()
          set(_nv_ota_profile "debug")
        endif()
      else()
        string(TOLOWER "${NV_RUNTIME_PROFILE}" _nv_ota_profile)
      endif()
      if(_nv_ota_profile STREQUAL "release")
        list(APPEND _nv_ota_cargo_args --release)
      endif()
      if(_nv_ota_rustc_args)
        list(APPEND _nv_ota_cargo_args -- ${_nv_ota_rustc_args})
      endif()
      set(_nv_ota_lib_path "${_nv_ota_target_prefix}/${_nv_ota_profile}/${_nv_ota_lib_name}")
      set(_nv_ota_byproducts "${_nv_ota_lib_path}")
      if(WIN32 AND NOT _nv_ota_is_static)
        set(_nv_ota_implib_path "${_nv_ota_target_prefix}/${_nv_ota_profile}/${_nv_ota_implib_name}")
        list(APPEND _nv_ota_byproducts "${_nv_ota_implib_path}")
      endif()
      add_custom_target(nv_ota_guest_cargo_build
        COMMAND ${_nv_ota_cargo_cmd} ${_nv_ota_cargo_args}
        WORKING_DIRECTORY "${_nv_ota_repo_root}"
        BYPRODUCTS ${_nv_ota_byproducts}
        COMMENT "Building nativeview-guest-wasm ${_nv_ota_crate_type} (${_nv_ota_profile})"
        COMMAND_EXPAND_LISTS
        VERBATIM)
    endif()
  endif()

  if(_nv_ota_headers_only)
    add_library(nv_ota_guest_cabi INTERFACE)
    add_library(nv::ota_guest_cabi ALIAS nv_ota_guest_cabi)
    set_target_properties(nv_ota_guest_cabi PROPERTIES INTERFACE_INCLUDE_DIRECTORIES "${_nv_ota_include_dir}")
  elseif(_nv_ota_is_static)
    add_library(nv_ota_guest_cabi STATIC IMPORTED GLOBAL)
    add_library(nv::ota_guest_cabi ALIAS nv_ota_guest_cabi)
    if(_nv_ota_is_multiconfig)
      set_target_properties(nv_ota_guest_cabi PROPERTIES
        IMPORTED_CONFIGURATIONS "DEBUG;RELEASE;RELWITHDEBINFO;MINSIZEREL"
        IMPORTED_LOCATION_DEBUG "${_nv_ota_debug_path}"
        IMPORTED_LOCATION_RELEASE "${_nv_ota_release_path}"
        IMPORTED_LOCATION_RELWITHDEBINFO "${_nv_ota_release_path}"
        IMPORTED_LOCATION_MINSIZEREL "${_nv_ota_release_path}")
    else()
      set_target_properties(nv_ota_guest_cabi PROPERTIES IMPORTED_LOCATION "${_nv_ota_lib_path}")
    endif()
    set_target_properties(nv_ota_guest_cabi PROPERTIES INTERFACE_INCLUDE_DIRECTORIES "${_nv_ota_include_dir}")
    if(APPLE)
      set_target_properties(nv_ota_guest_cabi PROPERTIES
        INTERFACE_LINK_LIBRARIES "-framework Security;-framework Foundation")
    endif()
    if(TARGET nv_ota_guest_cargo_build)
      add_dependencies(nv_ota_guest_cabi nv_ota_guest_cargo_build)
    endif()
  else()
    add_library(nv_ota_guest_cabi SHARED IMPORTED GLOBAL)
    add_library(nv::ota_guest_cabi ALIAS nv_ota_guest_cabi)
    if(_nv_ota_is_multiconfig)
      set_target_properties(nv_ota_guest_cabi PROPERTIES
        IMPORTED_CONFIGURATIONS "DEBUG;RELEASE;RELWITHDEBINFO;MINSIZEREL"
        IMPORTED_LOCATION_DEBUG "${_nv_ota_debug_path}"
        IMPORTED_LOCATION_RELEASE "${_nv_ota_release_path}"
        IMPORTED_LOCATION_RELWITHDEBINFO "${_nv_ota_release_path}"
        IMPORTED_LOCATION_MINSIZEREL "${_nv_ota_release_path}")
      if(WIN32)
        set_target_properties(nv_ota_guest_cabi PROPERTIES
          IMPORTED_IMPLIB_DEBUG "${_nv_ota_debug_implib}"
          IMPORTED_IMPLIB_RELEASE "${_nv_ota_release_implib}"
          IMPORTED_IMPLIB_RELWITHDEBINFO "${_nv_ota_release_implib}"
          IMPORTED_IMPLIB_MINSIZEREL "${_nv_ota_release_implib}")
      endif()
    else()
      set_target_properties(nv_ota_guest_cabi PROPERTIES IMPORTED_LOCATION "${_nv_ota_lib_path}")
      if(WIN32 AND _nv_ota_implib_path)
        set_target_properties(nv_ota_guest_cabi PROPERTIES IMPORTED_IMPLIB "${_nv_ota_implib_path}")
      endif()
    endif()
    set_target_properties(nv_ota_guest_cabi PROPERTIES INTERFACE_INCLUDE_DIRECTORIES "${_nv_ota_include_dir}")
    if(APPLE)
      set_target_properties(nv_ota_guest_cabi PROPERTIES
        IMPORTED_SONAME "@rpath/libnativeview_guest_wasm.dylib"
        INTERFACE_LINK_OPTIONS "LINKER:-rpath,@loader_path")
    elseif(UNIX AND NOT ANDROID)
      set_target_properties(nv_ota_guest_cabi PROPERTIES
        IMPORTED_SONAME "libnativeview_guest_wasm.so"
        INTERFACE_LINK_OPTIONS "LINKER:-rpath,$ORIGIN:$ORIGIN/usr/lib")
    endif()
    if(TARGET nv_ota_guest_cargo_build)
      add_dependencies(nv_ota_guest_cabi nv_ota_guest_cargo_build)
    endif()
  endif()
endif()
