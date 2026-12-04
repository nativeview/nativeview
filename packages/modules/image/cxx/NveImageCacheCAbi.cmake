# Shared CMake helper exposing `nve::image_cache_cabi` (`libnve_image` cdylib built from
# `packages/modules/image` with `--features c-api`) so native image leaves (`nve_image_gtk`,
# `nve_image_qt`, `nve_image_windows`, and `hosts/android-shell`) link `nve_image_cache_*`
# without duplicating Rust std/allocator symbols alongside `libnve_runtime.a` and without any
# dependency from `packages/core/runtime` onto `packages/modules/image`.
include_guard(GLOBAL)

if(NOT TARGET nve_image_cache_cabi)
  get_filename_component(_nve_img_repo_root "${CMAKE_CURRENT_LIST_DIR}/../../../.." ABSOLUTE)
  include("${_nve_img_repo_root}/cxx/cmake/NveCargoEnv.cmake")

  set(NVE_IMAGE_CACHE_PREBUILT_LIB "" CACHE FILEPATH "Optional prebuilt libnve_image shared library path")
  set(NVE_IMAGE_CACHE_PREBUILT_IMPLIB "" CACHE FILEPATH "Optional prebuilt nve_image import library path (Windows)")

  if(WIN32)
    set(_nve_img_lib_name "nve_image.dll")
    if(MSVC)
      set(_nve_img_implib_name "nve_image.dll.lib")
    else()
      set(_nve_img_implib_name "libnve_image.dll.a")
    endif()
  elseif(APPLE)
    set(_nve_img_lib_name "libnve_image.dylib")
  else()
    set(_nve_img_lib_name "libnve_image.so")
  endif()

  set(_nve_img_is_multiconfig FALSE)
  set(_nve_img_headers_only FALSE)
  if(NVE_IMAGE_CACHE_PREBUILT_LIB)
    if(NOT EXISTS "${NVE_IMAGE_CACHE_PREBUILT_LIB}")
      message(FATAL_ERROR
        "NveImageCacheCAbi.cmake: NVE_IMAGE_CACHE_PREBUILT_LIB does not exist: '${NVE_IMAGE_CACHE_PREBUILT_LIB}'")
    endif()
    set(_nve_img_lib_path "${NVE_IMAGE_CACHE_PREBUILT_LIB}")
    if(WIN32)
      if(NOT NVE_IMAGE_CACHE_PREBUILT_IMPLIB)
        message(FATAL_ERROR
          "NveImageCacheCAbi.cmake: WIN32 requires -DNVE_IMAGE_CACHE_PREBUILT_IMPLIB=/path/to/${_nve_img_implib_name} when NVE_IMAGE_CACHE_PREBUILT_LIB is set")
      endif()
      if(NOT EXISTS "${NVE_IMAGE_CACHE_PREBUILT_IMPLIB}")
        message(FATAL_ERROR
          "NveImageCacheCAbi.cmake: NVE_IMAGE_CACHE_PREBUILT_IMPLIB does not exist: '${NVE_IMAGE_CACHE_PREBUILT_IMPLIB}'")
      endif()
      set(_nve_img_implib_path "${NVE_IMAGE_CACHE_PREBUILT_IMPLIB}")
    endif()
  elseif(NVE_RUNTIME_SKIP_CARGO)
    set(_nve_img_headers_only TRUE)
  else()
    find_program(_nve_img_cargo_bin cargo
      HINTS "$ENV{CARGO_HOME}/bin" "$ENV{HOME}/.cargo/bin" "$ENV{USERPROFILE}/.cargo/bin")
    if(NOT _nve_img_cargo_bin)
      message(FATAL_ERROR
        "NveImageCacheCAbi.cmake: 'cargo' was not found. Install Rust/Cargo or pass -DNVE_IMAGE_CACHE_PREBUILT_LIB=...")
    endif()

    if(DEFINED ENV{CARGO_TARGET_DIR} AND NOT "$ENV{CARGO_TARGET_DIR}" STREQUAL "")
      set(_nve_img_target_dir "$ENV{CARGO_TARGET_DIR}")
    else()
      set(_nve_img_target_dir "${_nve_img_repo_root}/target")
    endif()

    set(_nve_img_cargo_args rustc --locked -p nve-image --features c-api --lib --crate-type cdylib)
    nve_resolve_cargo_target(_nve_img_cargo_target "${NVE_RUNTIME_CARGO_TARGET}")

    set(_nve_img_cargo_env)
    if(_nve_img_cargo_target)
      list(APPEND _nve_img_cargo_args --target "${_nve_img_cargo_target}")
      set(_nve_img_target_prefix "${_nve_img_target_dir}/${_nve_img_cargo_target}")
      nve_resolve_cargo_env("${_nve_img_cargo_target}" _nve_img_cargo_env)
    else()
      set(_nve_img_target_prefix "${_nve_img_target_dir}")
    endif()

    set(_nve_img_rustc_args)
    if(ANDROID OR _nve_img_cargo_target MATCHES "-android")
      list(APPEND _nve_img_rustc_args -C link-arg=-Wl,-soname,libnve_image.so)
    elseif(APPLE)
      list(APPEND _nve_img_rustc_args -C link-arg=-Wl,-install_name,@rpath/libnve_image.dylib)
    elseif(UNIX)
      list(APPEND _nve_img_rustc_args -C link-arg=-Wl,-soname,libnve_image.so)
    endif()

    if(_nve_img_cargo_env)
      set(_nve_img_cargo_cmd "${CMAKE_COMMAND}" -E env ${_nve_img_cargo_env} "${_nve_img_cargo_bin}")
    else()
      set(_nve_img_cargo_cmd "${_nve_img_cargo_bin}")
    endif()

    if("${NVE_RUNTIME_PROFILE}" STREQUAL "" AND CMAKE_CONFIGURATION_TYPES)
      set(_nve_img_is_multiconfig TRUE)
      set(_nve_img_debug_path "${_nve_img_target_prefix}/debug/${_nve_img_lib_name}")
      set(_nve_img_release_path "${_nve_img_target_prefix}/release/${_nve_img_lib_name}")
      set(_nve_img_byproducts "${_nve_img_debug_path}" "${_nve_img_release_path}")
      if(WIN32)
        set(_nve_img_debug_implib "${_nve_img_target_prefix}/debug/${_nve_img_implib_name}")
        set(_nve_img_release_implib "${_nve_img_target_prefix}/release/${_nve_img_implib_name}")
        list(APPEND _nve_img_byproducts "${_nve_img_debug_implib}" "${_nve_img_release_implib}")
      endif()
      set(_nve_img_mc_args ${_nve_img_cargo_args} $<$<NOT:$<CONFIG:Debug>>:--release>)
      if(_nve_img_rustc_args)
        list(APPEND _nve_img_mc_args -- ${_nve_img_rustc_args})
      endif()
      add_custom_target(nve_image_cache_cargo_build
        COMMAND ${_nve_img_cargo_cmd} ${_nve_img_mc_args}
        WORKING_DIRECTORY "${_nve_img_repo_root}"
        BYPRODUCTS ${_nve_img_byproducts}
        COMMENT "Building nve-image c-api cdylib ($<CONFIG>)"
        COMMAND_EXPAND_LISTS
        VERBATIM)
    else()
      if("${NVE_RUNTIME_PROFILE}" STREQUAL "")
        string(TOLOWER "${CMAKE_BUILD_TYPE}" _nve_img_bt)
        if(_nve_img_bt STREQUAL "release" OR _nve_img_bt STREQUAL "relwithdebinfo" OR _nve_img_bt STREQUAL "minsizerel")
          set(_nve_img_profile "release")
        else()
          set(_nve_img_profile "debug")
        endif()
      else()
        string(TOLOWER "${NVE_RUNTIME_PROFILE}" _nve_img_profile)
      endif()
      if(_nve_img_profile STREQUAL "release")
        list(APPEND _nve_img_cargo_args --release)
      endif()
      if(_nve_img_rustc_args)
        list(APPEND _nve_img_cargo_args -- ${_nve_img_rustc_args})
      endif()
      set(_nve_img_lib_path "${_nve_img_target_prefix}/${_nve_img_profile}/${_nve_img_lib_name}")
      set(_nve_img_byproducts "${_nve_img_lib_path}")
      if(WIN32)
        set(_nve_img_implib_path "${_nve_img_target_prefix}/${_nve_img_profile}/${_nve_img_implib_name}")
        list(APPEND _nve_img_byproducts "${_nve_img_implib_path}")
      endif()
      add_custom_target(nve_image_cache_cargo_build
        COMMAND ${_nve_img_cargo_cmd} ${_nve_img_cargo_args}
        WORKING_DIRECTORY "${_nve_img_repo_root}"
        BYPRODUCTS ${_nve_img_byproducts}
        COMMENT "Building nve-image c-api cdylib (${_nve_img_profile})"
        COMMAND_EXPAND_LISTS
        VERBATIM)
    endif()
  endif()

  if(_nve_img_headers_only)
    add_library(nve_image_cache_cabi INTERFACE)
    add_library(nve::image_cache_cabi ALIAS nve_image_cache_cabi)
  else()
    add_library(nve_image_cache_cabi SHARED IMPORTED GLOBAL)
    add_library(nve::image_cache_cabi ALIAS nve_image_cache_cabi)
    if(_nve_img_is_multiconfig)
      set_target_properties(nve_image_cache_cabi PROPERTIES
        IMPORTED_CONFIGURATIONS "DEBUG;RELEASE;RELWITHDEBINFO;MINSIZEREL"
        IMPORTED_LOCATION_DEBUG "${_nve_img_debug_path}"
        IMPORTED_LOCATION_RELEASE "${_nve_img_release_path}"
        IMPORTED_LOCATION_RELWITHDEBINFO "${_nve_img_release_path}"
        IMPORTED_LOCATION_MINSIZEREL "${_nve_img_release_path}")
      if(WIN32)
        set_target_properties(nve_image_cache_cabi PROPERTIES
          IMPORTED_IMPLIB_DEBUG "${_nve_img_debug_implib}"
          IMPORTED_IMPLIB_RELEASE "${_nve_img_release_implib}"
          IMPORTED_IMPLIB_RELWITHDEBINFO "${_nve_img_release_implib}"
          IMPORTED_IMPLIB_MINSIZEREL "${_nve_img_release_implib}")
      endif()
    else()
      set_target_properties(nve_image_cache_cabi PROPERTIES
        IMPORTED_LOCATION "${_nve_img_lib_path}")
      if(WIN32)
        set_target_properties(nve_image_cache_cabi PROPERTIES
          IMPORTED_IMPLIB "${_nve_img_implib_path}")
      endif()
    endif()
    if(APPLE)
      set_target_properties(nve_image_cache_cabi PROPERTIES
        INTERFACE_LINK_OPTIONS "LINKER:-rpath,@loader_path")
    elseif(UNIX AND NOT ANDROID)
      set_target_properties(nve_image_cache_cabi PROPERTIES
        IMPORTED_SONAME "libnve_image.so"
        INTERFACE_LINK_OPTIONS "LINKER:-rpath,$ORIGIN")
    endif()
    if(TARGET nve_image_cache_cargo_build)
      add_dependencies(nve_image_cache_cabi nve_image_cache_cargo_build)
    endif()
  endif()
endif()
