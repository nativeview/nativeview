cmake_minimum_required(VERSION 3.24)

# Derive numeric CMake project version from `sdk-manifest.json` when packed in an SDK archive.
set(_nv_project_version "0.1.0")
if(EXISTS "${CMAKE_CURRENT_SOURCE_DIR}/sdk-manifest.json")
  file(READ "${CMAKE_CURRENT_SOURCE_DIR}/sdk-manifest.json" _nv_sdk_manifest_json)
  string(JSON _nv_manifest_ver ERROR_VARIABLE _nv_manifest_ver_err GET "${_nv_sdk_manifest_json}" version)
  if(NOT _nv_manifest_ver_err AND _nv_manifest_ver MATCHES "^([0-9]+\\.[0-9]+\\.[0-9]+)")
    set(_nv_project_version "${CMAKE_MATCH_1}")
  endif()
  unset(_nv_sdk_manifest_json)
  unset(_nv_manifest_ver)
  unset(_nv_manifest_ver_err)
endif()

project(nativeview VERSION ${_nv_project_version} LANGUAGES C CXX)

include(GNUInstallDirs)
include(CMakePackageConfigHelpers)

if(NOT DEFINED NV_SDK_ROOT AND EXISTS "${CMAKE_CURRENT_SOURCE_DIR}/sdk-manifest.json")
  set(NV_SDK_ROOT "${CMAKE_CURRENT_SOURCE_DIR}")
endif()

# 1. Core ABI headers (`nativeview::host_cxx`) + runtime (`nativeview::runtime`).
#    When `sdk-manifest.json` sets `"prebuilt_codegen": true`, `NvCodegen.cmake` automatically
#    enables `NV_SKIP_CODEGEN=ON` and validates pre-materialized headers without invoking Cargo.
#    When `NV_RUNTIME_PREBUILT_LIB` or `${NV_SDK_ROOT}/lib/<triple>/libnv_runtime.{a,lib}` exists,
#    `NvRuntime.cmake` exposes an IMPORTED `nativeview::runtime` target and sets `NV_RUNTIME_SKIP_CARGO=ON`.
include("${CMAKE_CURRENT_SOURCE_DIR}/cxx/cmake/NvCodegen.cmake")
nv_ensure_abi_codegen()
include("${CMAKE_CURRENT_SOURCE_DIR}/cxx/cmake/NvRuntime.cmake")

# Helper: normalize a subdirectory target so it exports cleanly under `nativeview::<export_name>`
# with zero raw source-tree paths in `INTERFACE_INCLUDE_DIRECTORIES`.
function(_nv_prepare_export_target target export_name install_inc_rel)
  if(NOT TARGET ${target})
    return()
  endif()
  if(NOT TARGET nativeview::${export_name})
    add_library(nativeview::${export_name} ALIAS ${target})
  endif()
  set_target_properties(${target} PROPERTIES EXPORT_NAME ${export_name})

  get_target_property(_inc_dirs ${target} INTERFACE_INCLUDE_DIRECTORIES)
  if(_inc_dirs)
    set(_clean_dirs)
    foreach(_dir IN LISTS _inc_dirs)
      if(_dir MATCHES "^\\$<BUILD_INTERFACE:" OR _dir MATCHES "^\\$<INSTALL_INTERFACE:")
        list(APPEND _clean_dirs "${_dir}")
      else()
        list(APPEND _clean_dirs "$<BUILD_INTERFACE:${_dir}>")
      endif()
    endforeach()
    if(NOT "${install_inc_rel}" STREQUAL "")
      set(_install_genex "$<INSTALL_INTERFACE:${install_inc_rel}>")
      if(NOT "${_install_genex}" IN_LIST _clean_dirs)
        list(APPEND _clean_dirs "${_install_genex}")
      endif()
    endif()
    set_target_properties(${target} PROPERTIES INTERFACE_INCLUDE_DIRECTORIES "${_clean_dirs}")
  elseif(NOT "${install_inc_rel}" STREQUAL "")
    set_target_properties(${target} PROPERTIES INTERFACE_INCLUDE_DIRECTORIES "$<INSTALL_INTERFACE:${install_inc_rel}>")
  endif()
endfunction()

get_property(_nv_rt_has_lib GLOBAL PROPERTY NV_RUNTIME_HAS_LIBRARY)
if(NOT _nv_rt_has_lib)
  set(_nv_rt_has_lib OFF)
endif()

option(NV_INSTALL "Generate install rules and CMake package config for nativeview" ${PROJECT_IS_TOP_LEVEL})
option(NV_BUILD_OS_MODULES "Expose/build the aggregate nativeview::os_modules shared library" ${_nv_rt_has_lib})
option(NV_BUILD_BACKEND_APPLE "Expose/build nativeview::backend_apple on Apple platforms" ${APPLE})
option(NV_ENABLE_EXPERIMENTAL_WINDOWS_BACKEND "Opt-in experimental nativeview::backend_windows target" OFF)

if(APPLE AND (NV_BUILD_OS_MODULES OR NV_BUILD_BACKEND_APPLE))
  if(NOT DEFINED CMAKE_OBJC_COMPILER AND CMAKE_C_COMPILER)
    set(CMAKE_OBJC_COMPILER "${CMAKE_C_COMPILER}")
  endif()
  if(NOT DEFINED CMAKE_OBJCXX_COMPILER AND CMAKE_CXX_COMPILER)
    set(CMAKE_OBJCXX_COMPILER "${CMAKE_CXX_COMPILER}")
  endif()
  enable_language(OBJC)
  enable_language(OBJCXX)
endif()

# Probe optional desktop toolkits quietly so missing GTK4 / Qt6 never breaks CMake configure.
set(_nv_has_gtk4 FALSE)
if(EXISTS "${CMAKE_CURRENT_SOURCE_DIR}/packages/backends/gtk/CMakeLists.txt")
  find_package(PkgConfig QUIET)
  if(PkgConfig_FOUND)
    pkg_check_modules(GTK4 QUIET IMPORTED_TARGET gtk4)
    if(TARGET PkgConfig::GTK4)
      set(_nv_has_gtk4 TRUE)
    endif()
  endif()
endif()
option(NV_BUILD_BACKEND_GTK "Expose/build nativeview::backend_gtk when GTK4 is available" ${_nv_has_gtk4})

set(_nv_has_qt6 FALSE)
if(EXISTS "${CMAKE_CURRENT_SOURCE_DIR}/packages/backends/qt/CMakeLists.txt")
  foreach(_nv_qt_hint IN ITEMS
      "/opt/homebrew/opt/qt" "/opt/homebrew/opt/qtbase" "/opt/homebrew/opt/qtdeclarative" "/opt/homebrew/opt/qtsvg"
      "/usr/local/opt/qt" "/usr/local/opt/qtbase" "/usr/local/opt/qtdeclarative" "/usr/local/opt/qtsvg")
    if(EXISTS "${_nv_qt_hint}")
      list(APPEND CMAKE_PREFIX_PATH "${_nv_qt_hint}")
      list(APPEND QT_ADDITIONAL_PACKAGES_PREFIX_PATH "${_nv_qt_hint}")
    endif()
  endforeach()
  find_package(Qt6 6.8 QUIET COMPONENTS Widgets Svg OPTIONAL_COMPONENTS Quick Qml)
  if(TARGET Qt6::Widgets AND TARGET Qt6::Svg)
    set(_nv_has_qt6 TRUE)
  endif()
endif()
option(NV_BUILD_BACKEND_QT "Expose/build nativeview::backend_qt (and qt_quick) when Qt 6.8+ is available" ${_nv_has_qt6})

# For `FetchContent` / `add_subdirectory` consumers, mark compiled libraries `EXCLUDE_FROM_ALL`
# so header-only `nativeview::host_cxx` consumers compile zero unneeded backend/module targets.
set(_nv_compiled_sub_arg)
if(NOT PROJECT_IS_TOP_LEVEL)
  set(_nv_compiled_sub_arg EXCLUDE_FROM_ALL)
endif()

set(_nv_export_targets nv_host_cxx)

# 2. Wave 1 Direct-FFI C++ header-only module targets (9 targets).
set(_nv_wave1_direct_modules
  app-scene
  camera
  clipboard
  desktop-menu
  filesystem
  haptics
  linking
  secure-store
  system-env
)
foreach(_cap IN LISTS _nv_wave1_direct_modules)
  string(REPLACE "-" "_" _snake "${_cap}")
  set(_mod_dir "${CMAKE_CURRENT_SOURCE_DIR}/packages/modules/${_cap}")
  if(EXISTS "${_mod_dir}/CMakeLists.txt")
    if(NOT TARGET nv_${_snake}_cxx)
      add_subdirectory("${_mod_dir}" "${CMAKE_BINARY_DIR}/nv_os_modules/${_cap}" EXCLUDE_FROM_ALL)
    endif()
    if(TARGET nv_${_snake}_cxx)
      _nv_prepare_export_target(nv_${_snake}_cxx "${_snake}_cxx" "${CMAKE_INSTALL_INCLUDEDIR}")
      list(APPEND _nv_export_targets nv_${_snake}_cxx)
    endif()
  endif()
endforeach()

# 3. Aggregate OS modules shared library (`nativeview::os_modules`).
if(NV_BUILD_OS_MODULES AND EXISTS "${CMAKE_CURRENT_SOURCE_DIR}/cxx/os-modules/CMakeLists.txt")
  if(NOT TARGET nv_os_modules)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/cxx/os-modules" "${CMAKE_BINARY_DIR}/nv_os_modules_lib" ${_nv_compiled_sub_arg})
  endif()
  if(TARGET nv_os_modules)
    _nv_prepare_export_target(nv_os_modules os_modules "${CMAKE_INSTALL_INCLUDEDIR}")
    if(PROJECT_IS_TOP_LEVEL OR NV_INSTALL)
      list(APPEND _nv_export_targets nv_os_modules)
    endif()
  endif()
endif()

# 4. Available Wave 1 platform backends (+ opt-in experimental Windows backend).
set(NV_CONFIG_FIND_GTK "")
set(NV_CONFIG_FIND_QT "")
set(NV_CONFIG_QT_EXTRA_COMPONENTS "")

if(APPLE AND NV_BUILD_BACKEND_APPLE AND EXISTS "${CMAKE_CURRENT_SOURCE_DIR}/packages/backends/apple/CMakeLists.txt")
  if(NOT TARGET nv_backend_apple)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/packages/backends/apple" "${CMAKE_BINARY_DIR}/nv_backend_apple" ${_nv_compiled_sub_arg})
  endif()
  if(TARGET nv_backend_apple)
    _nv_prepare_export_target(nv_backend_apple backend_apple "${CMAKE_INSTALL_INCLUDEDIR}/nv/backends/apple")
    if(PROJECT_IS_TOP_LEVEL OR NV_INSTALL)
      list(APPEND _nv_export_targets nv_backend_apple)
    endif()
  endif()
endif()

if(NV_BUILD_BACKEND_GTK AND EXISTS "${CMAKE_CURRENT_SOURCE_DIR}/packages/backends/gtk/CMakeLists.txt")
  if(NOT TARGET nv_backend_gtk)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/packages/backends/gtk" "${CMAKE_BINARY_DIR}/nv_backend_gtk" ${_nv_compiled_sub_arg})
  endif()
  if(TARGET nv_backend_gtk)
    _nv_prepare_export_target(nv_backend_gtk backend_gtk "${CMAKE_INSTALL_INCLUDEDIR}/nv/backends/gtk")
    if(PROJECT_IS_TOP_LEVEL OR NV_INSTALL)
      list(APPEND _nv_export_targets nv_backend_gtk)
      set(NV_CONFIG_FIND_GTK "find_dependency(PkgConfig)\nif(NOT TARGET PkgConfig::GTK4)\n  pkg_check_modules(GTK4 REQUIRED IMPORTED_TARGET gtk4)\nendif()")
    endif()
  endif()
endif()

if(NV_BUILD_BACKEND_QT AND EXISTS "${CMAKE_CURRENT_SOURCE_DIR}/packages/backends/qt/CMakeLists.txt")
  if(NOT TARGET nv_backend_qt)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/packages/backends/qt" "${CMAKE_BINARY_DIR}/nv_backend_qt" ${_nv_compiled_sub_arg})
  endif()
  if(TARGET nv_backend_qt)
    _nv_prepare_export_target(nv_backend_qt backend_qt "${CMAKE_INSTALL_INCLUDEDIR}/nv/backends/qt")
    if(PROJECT_IS_TOP_LEVEL OR NV_INSTALL)
      list(APPEND _nv_export_targets nv_backend_qt)
      set(NV_CONFIG_FIND_QT "foreach(_nv_qt_hint IN ITEMS \"/opt/homebrew/opt/qt\" \"/opt/homebrew/opt/qtbase\" \"/opt/homebrew/opt/qtdeclarative\" \"/opt/homebrew/opt/qtsvg\" \"/usr/local/opt/qt\" \"/usr/local/opt/qtbase\" \"/usr/local/opt/qtdeclarative\" \"/usr/local/opt/qtsvg\")\n  if(EXISTS \"\${_nv_qt_hint}\")\n    list(APPEND CMAKE_PREFIX_PATH \"\${_nv_qt_hint}\")\n    list(APPEND QT_ADDITIONAL_PACKAGES_PREFIX_PATH \"\${_nv_qt_hint}\")\n  endif()\nendforeach()\nfind_dependency(Qt6 6.8 COMPONENTS Widgets Svg @NV_CONFIG_QT_EXTRA_COMPONENTS@)")
    endif()
  endif()
  if(TARGET nv_backend_qt_quick)
    _nv_prepare_export_target(nv_backend_qt_quick backend_qt_quick "${CMAKE_INSTALL_INCLUDEDIR}/nv/backends/qt")
    if(PROJECT_IS_TOP_LEVEL OR NV_INSTALL)
      list(APPEND _nv_export_targets nv_backend_qt_quick)
      set(NV_CONFIG_QT_EXTRA_COMPONENTS "Quick Qml")
    endif()
  endif()
  if(NV_CONFIG_FIND_QT)
    string(REPLACE "@NV_CONFIG_QT_EXTRA_COMPONENTS@" "${NV_CONFIG_QT_EXTRA_COMPONENTS}" NV_CONFIG_FIND_QT "${NV_CONFIG_FIND_QT}")
  endif()
endif()

if(NV_ENABLE_EXPERIMENTAL_WINDOWS_BACKEND AND EXISTS "${CMAKE_CURRENT_SOURCE_DIR}/packages/backends/windows/CMakeLists.txt")
  if(NOT TARGET nv_backend_windows)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/packages/backends/windows" "${CMAKE_BINARY_DIR}/nv_backend_windows" ${_nv_compiled_sub_arg})
  endif()
  if(TARGET nv_backend_windows)
    _nv_prepare_export_target(nv_backend_windows backend_windows "${CMAKE_INSTALL_INCLUDEDIR}/nv/backends/windows")
    if(PROJECT_IS_TOP_LEVEL OR NV_INSTALL)
      list(APPEND _nv_export_targets nv_backend_windows)
    endif()
  endif()
endif()

# 5. Package config generation & `cmake --install` rules (`find_package(nativeview 0.1.0 REQUIRED)`).
set(_nv_cmake_install_dir "${CMAKE_INSTALL_LIBDIR}/cmake/nativeview")

get_property(_nv_prebuilt_rt_file GLOBAL PROPERTY NV_RUNTIME_PREBUILT_FILE)
set(NV_INSTALLED_RUNTIME_LIB_NAME "")
if(_nv_prebuilt_rt_file AND EXISTS "${_nv_prebuilt_rt_file}")
  get_filename_component(NV_INSTALLED_RUNTIME_LIB_NAME "${_nv_prebuilt_rt_file}" NAME)
endif()

configure_package_config_file(
  "${CMAKE_CURRENT_SOURCE_DIR}/cxx/cmake/nativeviewConfig.cmake.in"
  "${CMAKE_CURRENT_BINARY_DIR}/cxx/cmake/nativeviewConfig.cmake"
  INSTALL_DESTINATION "${_nv_cmake_install_dir}"
)

write_basic_package_version_file(
  "${CMAKE_CURRENT_BINARY_DIR}/cxx/cmake/nativeviewConfigVersion.cmake"
  VERSION ${PROJECT_VERSION}
  COMPATIBILITY SameMinorVersion
)

if(NV_INSTALL)
  list(REMOVE_DUPLICATES _nv_export_targets)
  install(TARGETS ${_nv_export_targets}
    EXPORT nativeviewTargets
    ARCHIVE DESTINATION "${CMAKE_INSTALL_LIBDIR}"
    LIBRARY DESTINATION "${CMAKE_INSTALL_LIBDIR}"
    RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}"
    INCLUDES DESTINATION "${CMAKE_INSTALL_INCLUDEDIR}"
  )

  # Core host-cxx headers (including pre-materialized `nv/generated/*.generated.*`).
  install(DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}/packages/core/host-cxx/include/"
    DESTINATION "${CMAKE_INSTALL_INCLUDEDIR}"
  )

  # Shared `cxx/include/` and `cxx/os-modules/include/` headers.
  if(IS_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}/cxx/include")
    install(DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}/cxx/include/"
      DESTINATION "${CMAKE_INSTALL_INCLUDEDIR}"
    )
  endif()
  if(IS_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}/cxx/os-modules/include")
    install(DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}/cxx/os-modules/include/"
      DESTINATION "${CMAKE_INSTALL_INCLUDEDIR}"
    )
  endif()

  # Wave 1 Direct-FFI module headers (`nv/<snake>/*.generated.{h,hpp}`).
  foreach(_cap IN LISTS _nv_wave1_direct_modules)
    set(_mod_inc "${CMAKE_CURRENT_SOURCE_DIR}/packages/modules/${_cap}/cxx/include")
    if(IS_DIRECTORY "${_mod_inc}")
      install(DIRECTORY "${_mod_inc}/"
        DESTINATION "${CMAKE_INSTALL_INCLUDEDIR}"
      )
    endif()
  endforeach()

  # Installed backend public headers.
  if("nv_backend_apple" IN_LIST _nv_export_targets)
    install(DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}/packages/backends/apple/"
      DESTINATION "${CMAKE_INSTALL_INCLUDEDIR}/nv/backends/apple"
      FILES_MATCHING PATTERN "*.h" PATTERN "*.hpp"
      PATTERN "Sources" EXCLUDE
      PATTERN "Tests" EXCLUDE
    )
    if(IS_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}/packages/backends/apple/Sources/NativeViewAppleCore/include")
      install(DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}/packages/backends/apple/Sources/NativeViewAppleCore/include/"
        DESTINATION "${CMAKE_INSTALL_INCLUDEDIR}/nv/backends/apple"
      )
    endif()
  endif()
  foreach(_be gtk qt windows)
    if("nv_backend_${_be}" IN_LIST _nv_export_targets)
      install(DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}/packages/backends/${_be}/"
        DESTINATION "${CMAKE_INSTALL_INCLUDEDIR}/nv/backends/${_be}"
        FILES_MATCHING PATTERN "*.h" PATTERN "*.hpp"
        PATTERN "tests" EXCLUDE
      )
    endif()
  endforeach()

  # Install prebuilt `libnv_runtime` alongside exported targets when present.
  if(_nv_prebuilt_rt_file AND EXISTS "${_nv_prebuilt_rt_file}")
    install(FILES "${_nv_prebuilt_rt_file}"
      DESTINATION "${CMAKE_INSTALL_LIBDIR}"
    )
  endif()

  install(EXPORT nativeviewTargets
    FILE nativeviewTargets.cmake
    NAMESPACE nativeview::
    DESTINATION "${_nv_cmake_install_dir}"
  )

  install(FILES
    "${CMAKE_CURRENT_BINARY_DIR}/cxx/cmake/nativeviewConfig.cmake"
    "${CMAKE_CURRENT_BINARY_DIR}/cxx/cmake/nativeviewConfigVersion.cmake"
    DESTINATION "${_nv_cmake_install_dir}"
  )
endif()
