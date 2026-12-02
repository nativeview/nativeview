# Shared DRY CMake helpers for native C/C++/ObjC++ module leaves under `packages/modules/<cap>/`.
#
# Layout invariant:
#   - `packages/modules/<cap>/cxx/` holds ONLY cross-platform C/C++ ABI/codec headers (`include/`)
#     and cross-platform C++ tests (`tests/`).
#   - Platform/toolkit leaves live directly at the module root: `apple/`, `gtk/`, `qt/`, `windows/`,
#     `android/`, `dart/`, `web/`, `skia/`, `flutter/`, `react-native/`.
#   - OS modules declare all their C/C++/ObjC++ targets in one root `CMakeLists.txt` (next to
#     `Cargo.toml` and `Package.swift`) via `nve_define_os_module(...)`.

include_guard(GLOBAL)

include("${CMAKE_CURRENT_LIST_DIR}/NveCodegen.cmake")

function(_nve_mod_get_repo_root out_var)
  get_filename_component(_root "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/../.." ABSOLUTE)
  set(${out_var} "${_root}" PARENT_SCOPE)
endfunction()

function(nve_module_c_warnings out_var)
  if(MSVC)
    set(${out_var} /W4 /WX /utf-8 PARENT_SCOPE)
  else()
    set(${out_var} -Wall -Wextra -Werror PARENT_SCOPE)
  endif()
endfunction()

function(nve_module_warnings out_var)
  if(MSVC)
    set(${out_var} /W4 /WX /Zc:__cplusplus /utf-8 /permissive- PARENT_SCOPE)
  else()
    set(${out_var} -Wall -Wextra -Werror PARENT_SCOPE)
  endif()
endfunction()

function(_nve_link_frameworks target visibility)
  foreach(_fw IN LISTS ARGN)
    target_link_libraries(${target} ${visibility} "-framework ${_fw}")
  endforeach()
endfunction()

# Declares the header-only C/C++ ABI interface target `nve_<name>_cxx` (`nve::<name>_cxx`).
# Defaults `INCLUDE_DIR` to `${CMAKE_CURRENT_SOURCE_DIR}/cxx/include`.
function(nve_define_cxx_abi_target)
  cmake_parse_arguments(ARG "" "NAME;INCLUDE_DIR" "" ${ARGN})
  if(ARG_UNPARSED_ARGUMENTS)
    message(FATAL_ERROR "nve_define_cxx_abi_target: unexpected arguments: ${ARG_UNPARSED_ARGUMENTS}")
  endif()
  if(NOT ARG_NAME)
    message(FATAL_ERROR "nve_define_cxx_abi_target: NAME is required")
  endif()
  if(NOT ARG_INCLUDE_DIR)
    set(ARG_INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/cxx/include")
  endif()
  nve_ensure_abi_codegen()
  set(_target "nve_${ARG_NAME}_cxx")
  if(NOT TARGET ${_target})
    add_library(${_target} INTERFACE)
    add_library(nve::${ARG_NAME}_cxx ALIAS ${_target})
    target_include_directories(${_target} INTERFACE "${ARG_INCLUDE_DIR}")
    target_link_libraries(${_target} INTERFACE nve::host_cxx)
  endif()
endfunction()

# Declares a Direct-FFI OS module's header-only `cxx` ABI target plus its `EXCLUDE_FROM_ALL`
# platform leaves (`windows/`, `linux/`, `gtk/`, `qt/`, `apple/`) from `packages/modules/<cap>/CMakeLists.txt`.
function(nve_define_os_module)
  cmake_parse_arguments(
    ARG
    ""
    "NAME;LINUX_GIO_DEFINE;QT_LINUX_GIO_DEFINE"
    "WIN_SOURCES;WIN_LIBS;LINUX_SOURCES;GTK_SOURCES;QT_SOURCES;QT_MAC_SOURCES;QT_MAC_FRAMEWORKS;QT_WIN_LIBS;QT_LINUX_GIO_SOURCES;APPLE_SOURCES;APPLE_PRIVATE_INCLUDES;APPLE_FRAMEWORKS;APPLE_FRAMEWORKS_IOS;APPLE_FRAMEWORKS_MACOS"
    ${ARGN}
  )
  if(ARG_UNPARSED_ARGUMENTS)
    message(FATAL_ERROR "nve_define_os_module: unexpected arguments: ${ARG_UNPARSED_ARGUMENTS}")
  endif()
  if(NOT ARG_NAME)
    message(FATAL_ERROR "nve_define_os_module: NAME is required")
  endif()

  nve_define_cxx_abi_target(NAME ${ARG_NAME})
  nve_module_c_warnings(_c_warnings)
  nve_module_warnings(_warnings)
  _nve_mod_get_repo_root(_repo_root)
  set(_abi "nve::${ARG_NAME}_cxx")
  set(_root_cxx_include "${_repo_root}/cxx/include")

  # Portable + Win32 leaf (`windows/`).
  if(ARG_WIN_SOURCES AND NOT TARGET nve_${ARG_NAME}_win)
    set(_t "nve_${ARG_NAME}_win")
    add_library(${_t} STATIC EXCLUDE_FROM_ALL ${ARG_WIN_SOURCES})
    add_library(nve::${ARG_NAME}_win ALIAS ${_t})
    set_target_properties(${_t} PROPERTIES
      C_STANDARD 11 C_STANDARD_REQUIRED ON
      CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON
      AUTOMOC OFF)
    target_include_directories(${_t} PUBLIC
      "${CMAKE_CURRENT_SOURCE_DIR}"
      "${CMAKE_CURRENT_SOURCE_DIR}/windows")
    target_compile_options(${_t} PRIVATE
      $<$<COMPILE_LANGUAGE:C>:${_c_warnings}>
      $<$<COMPILE_LANGUAGE:CXX>:${_warnings}>)
    target_link_libraries(${_t} PUBLIC ${_abi})
    if(WIN32 AND ARG_WIN_LIBS)
      target_compile_definitions(${_t} PRIVATE NOMINMAX WIN32_LEAN_AND_MEAN UNICODE _UNICODE)
      target_link_libraries(${_t} PRIVATE ${ARG_WIN_LIBS})
    endif()
  endif()

  # Linux OS leaf (`linux/`), shared across GTK4, Qt 6, and `libnve_os_modules` (zero UI toolkit dep).
  if(ARG_LINUX_SOURCES AND NOT TARGET nve_${ARG_NAME}_linux)
    set(_t "nve_${ARG_NAME}_linux")
    add_library(${_t} STATIC EXCLUDE_FROM_ALL ${ARG_LINUX_SOURCES})
    add_library(nve::${ARG_NAME}_linux ALIAS ${_t})
    set_target_properties(${_t} PROPERTIES
      C_STANDARD 11 C_STANDARD_REQUIRED ON
      CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON
      AUTOMOC OFF)
    target_include_directories(${_t} PUBLIC
      "${CMAKE_CURRENT_SOURCE_DIR}"
      "${CMAKE_CURRENT_SOURCE_DIR}/linux"
      "${_root_cxx_include}")
    target_compile_options(${_t} PRIVATE
      $<$<COMPILE_LANGUAGE:C>:${_c_warnings}>
      $<$<COMPILE_LANGUAGE:CXX>:${_warnings}>)
    target_link_libraries(${_t} PUBLIC ${_abi})
    if(UNIX AND NOT APPLE AND ARG_LINUX_GIO_DEFINE)
      find_package(PkgConfig QUIET)
      if(PkgConfig_FOUND)
        set(_gio_prefix "_NVE_LINUX_${ARG_NAME}_GIO")
        pkg_check_modules(${_gio_prefix} QUIET IMPORTED_TARGET gio-2.0)
        if(TARGET PkgConfig::${_gio_prefix})
          target_compile_definitions(${_t} PRIVATE ${ARG_LINUX_GIO_DEFINE}=1)
          target_link_libraries(${_t} PRIVATE PkgConfig::${_gio_prefix})
        endif()
      endif()
    endif()
  endif()

  # GTK4 leaf (`gtk/`).
  if(ARG_GTK_SOURCES AND TARGET PkgConfig::GTK4 AND NOT TARGET nve_${ARG_NAME}_gtk)
    set(_t "nve_${ARG_NAME}_gtk")
    add_library(${_t} STATIC EXCLUDE_FROM_ALL ${ARG_GTK_SOURCES})
    add_library(nve::${ARG_NAME}_gtk ALIAS ${_t})
    set_target_properties(${_t} PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON AUTOMOC OFF)
    target_include_directories(${_t} PUBLIC
      "${CMAKE_CURRENT_SOURCE_DIR}"
      "${CMAKE_CURRENT_SOURCE_DIR}/gtk"
      "${_root_cxx_include}")
    target_compile_options(${_t} PRIVATE ${_warnings})
    target_link_libraries(${_t} PUBLIC ${_abi} PkgConfig::GTK4)
  endif()

  # Qt 6 Widgets leaf (`qt/`).
  if(ARG_QT_SOURCES AND TARGET Qt6::Widgets AND NOT TARGET nve_${ARG_NAME}_qt)
    set(_t "nve_${ARG_NAME}_qt")
    add_library(${_t} STATIC EXCLUDE_FROM_ALL ${ARG_QT_SOURCES})
    add_library(nve::${ARG_NAME}_qt ALIAS ${_t})
    set_target_properties(${_t} PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON AUTOMOC OFF)
    target_include_directories(${_t} PUBLIC
      "${CMAKE_CURRENT_SOURCE_DIR}"
      "${CMAKE_CURRENT_SOURCE_DIR}/qt"
      "${_root_cxx_include}")
    target_compile_definitions(${_t} PRIVATE QT_NO_KEYWORDS)
    target_compile_options(${_t} PRIVATE ${_warnings})
    target_link_libraries(${_t} PUBLIC ${_abi} Qt6::Widgets)
    if(APPLE)
      if(ARG_QT_MAC_SOURCES)
        get_property(_qt_enabled_langs GLOBAL PROPERTY ENABLED_LANGUAGES)
        if(NOT "OBJCXX" IN_LIST _qt_enabled_langs)
          message(FATAL_ERROR "nve_define_os_module(${ARG_NAME}): QT_MAC_SOURCES requires enable_language(OBJCXX) on Apple")
        endif()
        set_target_properties(${_t} PROPERTIES OBJCXX_STANDARD 20 OBJCXX_STANDARD_REQUIRED ON)
        target_sources(${_t} PRIVATE ${ARG_QT_MAC_SOURCES})
        set_source_files_properties(${ARG_QT_MAC_SOURCES} PROPERTIES COMPILE_OPTIONS "-fobjc-arc")
        _nve_link_frameworks(${_t} PRIVATE AppKit)
      endif()
      if(ARG_QT_MAC_FRAMEWORKS)
        _nve_link_frameworks(${_t} PRIVATE ${ARG_QT_MAC_FRAMEWORKS})
      endif()
    elseif(WIN32)
      if(ARG_QT_WIN_LIBS)
        target_compile_definitions(${_t} PRIVATE NOMINMAX WIN32_LEAN_AND_MEAN UNICODE _UNICODE)
        target_link_libraries(${_t} PRIVATE ${ARG_QT_WIN_LIBS})
      endif()
    elseif(ARG_QT_LINUX_GIO_DEFINE)
      find_package(PkgConfig QUIET)
      if(PkgConfig_FOUND)
        set(_gio_prefix "_NVE_QT_${ARG_NAME}_GIO")
        pkg_check_modules(${_gio_prefix} QUIET IMPORTED_TARGET gio-2.0)
        if(TARGET PkgConfig::${_gio_prefix})
          if(ARG_QT_LINUX_GIO_SOURCES)
            target_sources(${_t} PRIVATE ${ARG_QT_LINUX_GIO_SOURCES})
          endif()
          target_compile_definitions(${_t} PRIVATE ${ARG_QT_LINUX_GIO_DEFINE}=1)
          target_link_libraries(${_t} PRIVATE PkgConfig::${_gio_prefix})
        endif()
      endif()
    endif()
  endif()

  # Apple ObjC/ObjC++ leaf (`apple/`).
  get_property(_enabled_langs GLOBAL PROPERTY ENABLED_LANGUAGES)
  if(ARG_APPLE_SOURCES AND APPLE AND "OBJCXX" IN_LIST _enabled_langs AND NOT TARGET nve_${ARG_NAME}_apple)
    set(_t "nve_${ARG_NAME}_apple")
    add_library(${_t} STATIC EXCLUDE_FROM_ALL ${ARG_APPLE_SOURCES})
    add_library(nve::${ARG_NAME}_apple ALIAS ${_t})
    set_target_properties(${_t} PROPERTIES
      OBJC_STANDARD 11 OBJC_STANDARD_REQUIRED ON
      OBJCXX_STANDARD 20 OBJCXX_STANDARD_REQUIRED ON
      AUTOMOC OFF)
    target_include_directories(${_t} PUBLIC
      "${CMAKE_CURRENT_SOURCE_DIR}"
      "${CMAKE_CURRENT_SOURCE_DIR}/apple")
    if(ARG_APPLE_PRIVATE_INCLUDES)
      foreach(_inc IN LISTS ARG_APPLE_PRIVATE_INCLUDES)
        target_include_directories(${_t} PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/${_inc}")
      endforeach()
    endif()
    target_compile_options(${_t} PRIVATE -fobjc-arc ${_warnings})
    target_link_libraries(${_t} PUBLIC ${_abi})
    _nve_link_frameworks(${_t} PUBLIC Foundation ${ARG_APPLE_FRAMEWORKS})
    if(IOS)
      if(ARG_APPLE_FRAMEWORKS_IOS)
        _nve_link_frameworks(${_t} PUBLIC ${ARG_APPLE_FRAMEWORKS_IOS})
      endif()
    else()
      if(ARG_APPLE_FRAMEWORKS_MACOS)
        _nve_link_frameworks(${_t} PUBLIC ${ARG_APPLE_FRAMEWORKS_MACOS})
      endif()
    endif()
  endif()
endfunction()

# Declares an opt-in Apple native-view ObjC/ObjC++ leaf (`packages/modules/<cap>/apple/CMakeLists.txt`).
function(nve_define_apple_view_module)
  cmake_parse_arguments(ARG "" "NAME;CAP_DIR" "SOURCES;PUBLIC_INCLUDES;FRAMEWORKS" ${ARGN})
  if(ARG_UNPARSED_ARGUMENTS)
    message(FATAL_ERROR "nve_define_apple_view_module: unexpected arguments: ${ARG_UNPARSED_ARGUMENTS}")
  endif()
  if(NOT ARG_NAME OR NOT ARG_SOURCES)
    message(FATAL_ERROR "nve_define_apple_view_module: NAME and SOURCES are required")
  endif()
  if(NOT ARG_CAP_DIR)
    set(ARG_CAP_DIR "${ARG_NAME}")
  endif()

  nve_ensure_abi_codegen()
  nve_module_warnings(_warnings)
  _nve_mod_get_repo_root(_repo_root)
  set(_t "nve_${ARG_NAME}_apple")
  if(NOT TARGET ${_t})
    add_library(${_t} STATIC ${ARG_SOURCES})
    add_library(nve::${ARG_NAME}_apple ALIAS ${_t})
    set_target_properties(${_t} PROPERTIES
      C_STANDARD 11 C_STANDARD_REQUIRED ON
      OBJC_STANDARD 11 OBJC_STANDARD_REQUIRED ON
      CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON
      OBJCXX_STANDARD 20 OBJCXX_STANDARD_REQUIRED ON
      AUTOMOC OFF)
    target_include_directories(${_t} PUBLIC
      "${CMAKE_CURRENT_SOURCE_DIR}"
      "${_repo_root}/packages/modules/${ARG_CAP_DIR}/cxx/include"
      "${_repo_root}/hosts/apple-common")
    if(ARG_PUBLIC_INCLUDES)
      foreach(_inc IN LISTS ARG_PUBLIC_INCLUDES)
        target_include_directories(${_t} PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}/${_inc}")
      endforeach()
    endif()
    target_compile_options(${_t} PRIVATE -fobjc-arc ${_warnings})
    target_link_libraries(${_t} PUBLIC nve::host_cxx)
    _nve_link_frameworks(${_t} PUBLIC Foundation ${ARG_FRAMEWORKS})
    if(APPLE AND NOT IOS)
      _nve_link_frameworks(${_t} PUBLIC Cocoa)
    endif()
  endif()
endfunction()
