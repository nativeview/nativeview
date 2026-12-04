# Shared CMake helper exposing `nv::runtime` (`libnv_runtime`) to native C/C++/Apple/Android/Win32
# hosts via the single-entry `nv_runtime_get_interface` C ABI.
#
# Usage:
#   include("${CMAKE_CURRENT_LIST_DIR}/NvRuntime.cmake")
#   target_link_libraries(my_host PRIVATE nv::host_cxx nv::runtime)
#
# Configuration knobs:
#   -DNV_RUNTIME_PREBUILT_LIB=/path/to/libnv_runtime.a   Use a prebuilt staticlib (skips Cargo)
#   -DNV_RUNTIME_PROFILE=debug|release                    Cargo profile (defaults from CMAKE_BUILD_TYPE)
#   -DNV_RUNTIME_NO_DEFAULT_FEATURES=ON                   Omit default embedded `wire` feature
#   -DNV_RUNTIME_FEATURES="feat1,feat2"                   Optional extra Cargo features
#   -DNV_RUNTIME_CARGO_TARGET=<triple>                    Optional Cargo cross-compile target

include_guard(GLOBAL)

include("${CMAKE_CURRENT_LIST_DIR}/NvCargoEnv.cmake")
include("${CMAKE_CURRENT_LIST_DIR}/NvCodegen.cmake")
nv_ensure_abi_codegen()

if(NOT TARGET nv_runtime)
  get_filename_component(_nv_rt_repo_root "${CMAKE_CURRENT_LIST_DIR}/../.." ABSOLUTE)

  set(NV_RUNTIME_PREBUILT_LIB "" CACHE FILEPATH "Optional prebuilt libnv_runtime static library path")
  option(NV_RUNTIME_SKIP_CARGO "Expose nv::runtime headers without invoking Cargo (compile-only builds)" OFF)
  set(NV_RUNTIME_PROFILE "" CACHE STRING "Cargo profile for building nativeview-runtime (debug or release; empty derives from CMAKE_BUILD_TYPE)")
  option(NV_RUNTIME_NO_DEFAULT_FEATURES "Build nativeview-runtime with --no-default-features (disables embedded wire pairing)" OFF)
  set(NV_RUNTIME_FEATURES "" CACHE STRING "Optional comma-separated extra Cargo features for nativeview-runtime")
  set(NV_RUNTIME_CARGO_TARGET "" CACHE STRING "Optional Rust target triple for cross-compiling nativeview-runtime")

  if(WIN32 AND MSVC)
    set(_nv_rt_lib_name "nv_runtime.lib")
  else()
    set(_nv_rt_lib_name "libnv_runtime.a")
  endif()

  set(_nv_rt_is_multiconfig FALSE)
  set(_nv_rt_headers_only FALSE)
  if(NV_RUNTIME_PREBUILT_LIB)
    if(NOT EXISTS "${NV_RUNTIME_PREBUILT_LIB}")
      message(FATAL_ERROR
        "NvRuntime.cmake: NV_RUNTIME_PREBUILT_LIB does not exist: '${NV_RUNTIME_PREBUILT_LIB}'"
      )
    endif()
    set(_nv_rt_lib_path "${NV_RUNTIME_PREBUILT_LIB}")
  elseif(NV_RUNTIME_SKIP_CARGO)
    set(_nv_rt_headers_only TRUE)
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
        "-DNV_RUNTIME_PREBUILT_LIB=/path/to/${_nv_rt_lib_name}."
      )
    endif()

    if(DEFINED ENV{CARGO_TARGET_DIR} AND NOT "$ENV{CARGO_TARGET_DIR}" STREQUAL "")
      set(_nv_rt_target_dir "$ENV{CARGO_TARGET_DIR}")
    else()
      set(_nv_rt_target_dir "${_nv_rt_repo_root}/target")
    endif()

    set(_nv_rt_cargo_args rustc --locked -p nativeview-runtime --lib --crate-type staticlib)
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
        COMMENT "Building nativeview-runtime staticlib ($<CONFIG>)"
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
        COMMENT "Building nativeview-runtime staticlib (${_nv_rt_profile})"
        COMMAND_EXPAND_LISTS
        VERBATIM
      )
    endif()
  endif()

  if(_nv_rt_headers_only)
    add_library(nv_runtime INTERFACE)
    add_library(nv::runtime ALIAS nv_runtime)
    target_include_directories(nv_runtime INTERFACE "${_nv_rt_repo_root}/packages/core/host-cxx/include")
  else()
    add_library(nv_runtime STATIC IMPORTED GLOBAL)
    add_library(nv::runtime ALIAS nv_runtime)
    if(_nv_rt_is_multiconfig)
      set_target_properties(nv_runtime PROPERTIES
        IMPORTED_CONFIGURATIONS "DEBUG;RELEASE;RELWITHDEBINFO;MINSIZEREL"
        IMPORTED_LOCATION_DEBUG "${_nv_rt_debug_path}"
        IMPORTED_LOCATION_RELEASE "${_nv_rt_release_path}"
        IMPORTED_LOCATION_RELWITHDEBINFO "${_nv_rt_release_path}"
        IMPORTED_LOCATION_MINSIZEREL "${_nv_rt_release_path}"
        INTERFACE_INCLUDE_DIRECTORIES "${_nv_rt_repo_root}/packages/core/host-cxx/include"
      )
    else()
      set_target_properties(nv_runtime PROPERTIES
        IMPORTED_LOCATION "${_nv_rt_lib_path}"
        INTERFACE_INCLUDE_DIRECTORIES "${_nv_rt_repo_root}/packages/core/host-cxx/include"
      )
    endif()
    if(TARGET nv_runtime_cargo_build)
      add_dependencies(nv_runtime nv_runtime_cargo_build)
    endif()
  endif()

  # Per-platform native static libs matching `cargo rustc -p nativeview-runtime --lib --crate-type staticlib -- --print native-static-libs`.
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
