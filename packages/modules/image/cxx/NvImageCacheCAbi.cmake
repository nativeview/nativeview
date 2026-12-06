# Shared CMake helper exposing `nv::image_cache_cabi` (`libnativeview_image` cdylib built from
# `packages/modules/image` with `--features c-api`) so native image leaves (`nv_image_gtk`,
# `nv_image_qt`, `nv_image_windows`, and `hosts/android-shell`) link `nv_image_cache_*`
# without duplicating Rust std/allocator symbols alongside `libnv_runtime.a` and without any
# dependency from `packages/core/runtime` onto `packages/modules/image`.
include_guard(GLOBAL)

if(NOT TARGET nv_image_cache_cabi)
  get_filename_component(_nv_img_repo_root "${CMAKE_CURRENT_LIST_DIR}/../../../.." ABSOLUTE)
  include("${_nv_img_repo_root}/cxx/cmake/NvCargoEnv.cmake")

  set(NV_IMAGE_CACHE_PREBUILT_LIB "" CACHE FILEPATH "Optional prebuilt libnativeview_image shared library path")
  set(NV_IMAGE_CACHE_PREBUILT_IMPLIB "" CACHE FILEPATH "Optional prebuilt nativeview_image import library path (Windows)")

  if(WIN32)
    set(_nv_img_lib_name "nativeview_image.dll")
    if(MSVC)
      set(_nv_img_implib_name "nativeview_image.dll.lib")
    else()
      set(_nv_img_implib_name "libnativeview_image.dll.a")
    endif()
  elseif(APPLE)
    set(_nv_img_lib_name "libnativeview_image.dylib")
  else()
    set(_nv_img_lib_name "libnativeview_image.so")
  endif()

  set(_nv_img_is_multiconfig FALSE)
  set(_nv_img_headers_only FALSE)
  if(NV_IMAGE_CACHE_PREBUILT_LIB)
    if(NOT EXISTS "${NV_IMAGE_CACHE_PREBUILT_LIB}")
      message(FATAL_ERROR
        "NvImageCacheCAbi.cmake: NV_IMAGE_CACHE_PREBUILT_LIB does not exist: '${NV_IMAGE_CACHE_PREBUILT_LIB}'")
    endif()
    set(_nv_img_lib_path "${NV_IMAGE_CACHE_PREBUILT_LIB}")
    if(WIN32)
      if(NOT NV_IMAGE_CACHE_PREBUILT_IMPLIB)
        message(FATAL_ERROR
          "NvImageCacheCAbi.cmake: WIN32 requires -DNV_IMAGE_CACHE_PREBUILT_IMPLIB=/path/to/${_nv_img_implib_name} when NV_IMAGE_CACHE_PREBUILT_LIB is set")
      endif()
      if(NOT EXISTS "${NV_IMAGE_CACHE_PREBUILT_IMPLIB}")
        message(FATAL_ERROR
          "NvImageCacheCAbi.cmake: NV_IMAGE_CACHE_PREBUILT_IMPLIB does not exist: '${NV_IMAGE_CACHE_PREBUILT_IMPLIB}'")
      endif()
      set(_nv_img_implib_path "${NV_IMAGE_CACHE_PREBUILT_IMPLIB}")
    endif()
  elseif(NV_RUNTIME_SKIP_CARGO)
    set(_nv_img_headers_only TRUE)
  else()
    find_program(_nv_img_cargo_bin cargo
      HINTS "$ENV{CARGO_HOME}/bin" "$ENV{HOME}/.cargo/bin" "$ENV{USERPROFILE}/.cargo/bin")
    if(NOT _nv_img_cargo_bin)
      message(FATAL_ERROR
        "NvImageCacheCAbi.cmake: 'cargo' was not found. Install Rust/Cargo or pass -DNV_IMAGE_CACHE_PREBUILT_LIB=...")
    endif()

    if(DEFINED ENV{CARGO_TARGET_DIR} AND NOT "$ENV{CARGO_TARGET_DIR}" STREQUAL "")
      set(_nv_img_target_dir "$ENV{CARGO_TARGET_DIR}")
    else()
      set(_nv_img_target_dir "${_nv_img_repo_root}/target")
    endif()

    set(_nv_img_cargo_args rustc --locked -p nativeview-image --features c-api --lib --crate-type cdylib)
    nv_resolve_cargo_target(_nv_img_cargo_target "${NV_RUNTIME_CARGO_TARGET}")

    set(_nv_img_cargo_env)
    if(_nv_img_cargo_target)
      list(APPEND _nv_img_cargo_args --target "${_nv_img_cargo_target}")
      set(_nv_img_target_prefix "${_nv_img_target_dir}/${_nv_img_cargo_target}")
      nv_resolve_cargo_env("${_nv_img_cargo_target}" _nv_img_cargo_env)
    else()
      set(_nv_img_target_prefix "${_nv_img_target_dir}")
    endif()

    set(_nv_img_rustc_args)
    if(ANDROID OR _nv_img_cargo_target MATCHES "-android")
      list(APPEND _nv_img_rustc_args -C link-arg=-Wl,-soname,libnativeview_image.so)
    elseif(APPLE)
      list(APPEND _nv_img_rustc_args -C link-arg=-Wl,-install_name,@rpath/libnativeview_image.dylib)
    elseif(UNIX)
      list(APPEND _nv_img_rustc_args -C link-arg=-Wl,-soname,libnativeview_image.so)
    endif()

    if(_nv_img_cargo_env)
      set(_nv_img_cargo_cmd "${CMAKE_COMMAND}" -E env ${_nv_img_cargo_env} "${_nv_img_cargo_bin}")
    else()
      set(_nv_img_cargo_cmd "${_nv_img_cargo_bin}")
    endif()

    if("${NV_RUNTIME_PROFILE}" STREQUAL "" AND CMAKE_CONFIGURATION_TYPES)
      set(_nv_img_is_multiconfig TRUE)
      set(_nv_img_debug_path "${_nv_img_target_prefix}/debug/${_nv_img_lib_name}")
      set(_nv_img_release_path "${_nv_img_target_prefix}/release/${_nv_img_lib_name}")
      set(_nv_img_byproducts "${_nv_img_debug_path}" "${_nv_img_release_path}")
      if(WIN32)
        set(_nv_img_debug_implib "${_nv_img_target_prefix}/debug/${_nv_img_implib_name}")
        set(_nv_img_release_implib "${_nv_img_target_prefix}/release/${_nv_img_implib_name}")
        list(APPEND _nv_img_byproducts "${_nv_img_debug_implib}" "${_nv_img_release_implib}")
      endif()
      set(_nv_img_mc_args ${_nv_img_cargo_args} $<$<NOT:$<CONFIG:Debug>>:--release>)
      if(_nv_img_rustc_args)
        list(APPEND _nv_img_mc_args -- ${_nv_img_rustc_args})
      endif()
      add_custom_target(nv_image_cache_cargo_build
        COMMAND ${_nv_img_cargo_cmd} ${_nv_img_mc_args}
        WORKING_DIRECTORY "${_nv_img_repo_root}"
        BYPRODUCTS ${_nv_img_byproducts}
        COMMENT "Building nativeview-image c-api cdylib ($<CONFIG>)"
        COMMAND_EXPAND_LISTS
        VERBATIM)
    else()
      if("${NV_RUNTIME_PROFILE}" STREQUAL "")
        string(TOLOWER "${CMAKE_BUILD_TYPE}" _nv_img_bt)
        if(_nv_img_bt STREQUAL "release" OR _nv_img_bt STREQUAL "relwithdebinfo" OR _nv_img_bt STREQUAL "minsizerel")
          set(_nv_img_profile "release")
        else()
          set(_nv_img_profile "debug")
        endif()
      else()
        string(TOLOWER "${NV_RUNTIME_PROFILE}" _nv_img_profile)
      endif()
      if(_nv_img_profile STREQUAL "release")
        list(APPEND _nv_img_cargo_args --release)
      endif()
      if(_nv_img_rustc_args)
        list(APPEND _nv_img_cargo_args -- ${_nv_img_rustc_args})
      endif()
      set(_nv_img_lib_path "${_nv_img_target_prefix}/${_nv_img_profile}/${_nv_img_lib_name}")
      set(_nv_img_byproducts "${_nv_img_lib_path}")
      if(WIN32)
        set(_nv_img_implib_path "${_nv_img_target_prefix}/${_nv_img_profile}/${_nv_img_implib_name}")
        list(APPEND _nv_img_byproducts "${_nv_img_implib_path}")
      endif()
      add_custom_target(nv_image_cache_cargo_build
        COMMAND ${_nv_img_cargo_cmd} ${_nv_img_cargo_args}
        WORKING_DIRECTORY "${_nv_img_repo_root}"
        BYPRODUCTS ${_nv_img_byproducts}
        COMMENT "Building nativeview-image c-api cdylib (${_nv_img_profile})"
        COMMAND_EXPAND_LISTS
        VERBATIM)
    endif()
  endif()

  if(_nv_img_headers_only)
    add_library(nv_image_cache_cabi INTERFACE)
    add_library(nv::image_cache_cabi ALIAS nv_image_cache_cabi)
  else()
    add_library(nv_image_cache_cabi SHARED IMPORTED GLOBAL)
    add_library(nv::image_cache_cabi ALIAS nv_image_cache_cabi)
    if(_nv_img_is_multiconfig)
      set_target_properties(nv_image_cache_cabi PROPERTIES
        IMPORTED_CONFIGURATIONS "DEBUG;RELEASE;RELWITHDEBINFO;MINSIZEREL"
        IMPORTED_LOCATION_DEBUG "${_nv_img_debug_path}"
        IMPORTED_LOCATION_RELEASE "${_nv_img_release_path}"
        IMPORTED_LOCATION_RELWITHDEBINFO "${_nv_img_release_path}"
        IMPORTED_LOCATION_MINSIZEREL "${_nv_img_release_path}")
      if(WIN32)
        set_target_properties(nv_image_cache_cabi PROPERTIES
          IMPORTED_IMPLIB_DEBUG "${_nv_img_debug_implib}"
          IMPORTED_IMPLIB_RELEASE "${_nv_img_release_implib}"
          IMPORTED_IMPLIB_RELWITHDEBINFO "${_nv_img_release_implib}"
          IMPORTED_IMPLIB_MINSIZEREL "${_nv_img_release_implib}")
      endif()
    else()
      set_target_properties(nv_image_cache_cabi PROPERTIES
        IMPORTED_LOCATION "${_nv_img_lib_path}")
      if(WIN32)
        set_target_properties(nv_image_cache_cabi PROPERTIES
          IMPORTED_IMPLIB "${_nv_img_implib_path}")
      endif()
    endif()
    # The SONAME (`@rpath/...` install name on Apple) lets CMake put the cargo output dir on the
    # consumers' build-tree rpath; `@loader_path` / `$ORIGIN` cover a copy next to the executable.
    if(APPLE)
      set_target_properties(nv_image_cache_cabi PROPERTIES
        IMPORTED_SONAME "@rpath/libnativeview_image.dylib"
        INTERFACE_LINK_OPTIONS "LINKER:-rpath,@loader_path")
    elseif(UNIX AND NOT ANDROID)
      set_target_properties(nv_image_cache_cabi PROPERTIES
        IMPORTED_SONAME "libnativeview_image.so"
        INTERFACE_LINK_OPTIONS "LINKER:-rpath,$ORIGIN")
    endif()
    if(TARGET nv_image_cache_cargo_build)
      add_dependencies(nv_image_cache_cabi nv_image_cache_cargo_build)
    endif()
  endif()
endif()
