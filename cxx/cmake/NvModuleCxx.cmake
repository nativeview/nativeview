# Shared DRY CMake helpers for native C/C++/ObjC++ module leaves under `packages/modules/<cap>/`.
#
# Layout invariant:
#   - `packages/modules/<cap>/cxx/` holds ONLY cross-platform C/C++ ABI/codec headers (`include/`)
#     and cross-platform C++ tests (`tests/`).
#   - Platform/toolkit leaves live directly at the module root: `apple/`, `gtk/`, `qt/`, `windows/`,
#     `android/`, `dart/`, `web/`, `skia/`, `flutter/`, `react-native/`.
#   - OS modules declare all their C/C++/ObjC++ targets in one root `CMakeLists.txt` (next to
#     `Cargo.toml` and `Package.swift`) via `nv_define_os_module(...)`.

include_guard(GLOBAL)

include("${CMAKE_CURRENT_LIST_DIR}/NvCodegen.cmake")

function(_nv_mod_get_repo_root out_var)
  get_filename_component(_root "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/../.." ABSOLUTE)
  set(${out_var} "${_root}" PARENT_SCOPE)
endfunction()

function(nv_module_c_warnings out_var)
  if(MSVC)
    set(${out_var} /W4 /WX /utf-8 PARENT_SCOPE)
  else()
    set(${out_var} -Wall -Wextra -Werror PARENT_SCOPE)
  endif()
endfunction()

function(nv_module_warnings out_var)
  if(MSVC)
    set(${out_var} /W4 /WX /Zc:__cplusplus /utf-8 /permissive- PARENT_SCOPE)
  else()
    set(${out_var} -Wall -Wextra -Werror PARENT_SCOPE)
  endif()
endfunction()

# Declares the CTest `name`: one executable from `SOURCES`, warnings as errors, linked with `LIBS`.
function(nv_add_module_test name)
  cmake_parse_arguments(ARG "" "" "SOURCES;LIBS" ${ARGN})
  nv_module_warnings(_cxx_warnings)
  nv_module_c_warnings(_c_warnings)
  add_executable(${name} ${ARG_SOURCES})
  set_target_properties(${name} PROPERTIES
    C_STANDARD 11 C_STANDARD_REQUIRED ON
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_compile_options(${name} PRIVATE
    "$<$<COMPILE_LANGUAGE:C>:${_c_warnings}>" "$<$<COMPILE_LANGUAGE:CXX>:${_cxx_warnings}>")
  target_link_libraries(${name} PRIVATE ${ARG_LIBS})
  add_test(NAME ${name} COMMAND ${name})
endfunction()

function(_nv_link_frameworks target visibility)
  foreach(_fw IN LISTS ARGN)
    target_link_libraries(${target} ${visibility} "-framework ${_fw}")
  endforeach()
endfunction()

function(_nv_link_weak_frameworks target visibility)
  foreach(_fw IN LISTS ARGN)
    target_link_libraries(${target} ${visibility} "-weak_framework ${_fw}")
  endforeach()
endfunction()

# Declares the header-only C/C++ ABI interface target `nv_<name>_cxx` (`nv::<name>_cxx`).
# Defaults `INCLUDE_DIR` to `${CMAKE_CURRENT_SOURCE_DIR}/cxx/include`.
function(nv_define_cxx_abi_target)
  cmake_parse_arguments(ARG "" "NAME;INCLUDE_DIR" "" ${ARGN})
  if(ARG_UNPARSED_ARGUMENTS)
    message(FATAL_ERROR "nv_define_cxx_abi_target: unexpected arguments: ${ARG_UNPARSED_ARGUMENTS}")
  endif()
  if(NOT ARG_NAME)
    message(FATAL_ERROR "nv_define_cxx_abi_target: NAME is required")
  endif()
  if(NOT ARG_INCLUDE_DIR)
    set(ARG_INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/cxx/include")
  endif()
  nv_ensure_abi_codegen()
  set(_target "nv_${ARG_NAME}_cxx")
  if(NOT TARGET ${_target})
    _nv_mod_get_repo_root(_repo_root)
    add_library(${_target} INTERFACE)
    add_library(nv::${ARG_NAME}_cxx ALIAS ${_target})
    target_include_directories(${_target} INTERFACE "${ARG_INCLUDE_DIR}" "${_repo_root}/cxx/include")
    target_link_libraries(${_target} INTERFACE nv::host_cxx)
  endif()
endfunction()

function(_nv_attach_autoregister target name plat)
  set(_sym "nv_${name}_${plat}_autoregister_anchor")
  if(APPLE)
    target_link_options(${target} INTERFACE "-Wl,-u,_${_sym}")
  elseif(MSVC)
    target_link_options(${target} INTERFACE "/INCLUDE:${_sym}")
  else()
    target_link_options(${target} INTERFACE "-Wl,-u,${_sym}")
  endif()
endfunction()

# Declares a Direct-FFI OS module's header-only `cxx` ABI target plus its `EXCLUDE_FROM_ALL`
# platform leaves (`windows/`, `linux/`, `gtk/`, `qt/`, `apple/`) from `packages/modules/<cap>/CMakeLists.txt`.
function(nv_define_os_module)
  cmake_parse_arguments(
    ARG
    "AUTOREGISTER"
    "NAME;LINUX_GIO_DEFINE"
    "WIN_SOURCES;WIN_LIBS;LINUX_SOURCES;GTK_SOURCES;QT_SOURCES;APPLE_SOURCES;APPLE_PRIVATE_INCLUDES;APPLE_FRAMEWORKS;APPLE_FRAMEWORKS_IOS;APPLE_FRAMEWORKS_MACOS;APPLE_WEAK_FRAMEWORKS;APPLE_WEAK_FRAMEWORKS_IOS;APPLE_WEAK_FRAMEWORKS_MACOS"
    ${ARGN}
  )
  if(ARG_UNPARSED_ARGUMENTS)
    message(FATAL_ERROR "nv_define_os_module: unexpected arguments: ${ARG_UNPARSED_ARGUMENTS}")
  endif()
  if(NOT ARG_NAME)
    message(FATAL_ERROR "nv_define_os_module: NAME is required")
  endif()

  nv_define_cxx_abi_target(NAME ${ARG_NAME})
  nv_module_c_warnings(_c_warnings)
  nv_module_warnings(_warnings)
  _nv_mod_get_repo_root(_repo_root)
  set(_abi "nv::${ARG_NAME}_cxx")
  set(_root_cxx_include "${_repo_root}/cxx/include")

  # Portable + Win32 leaf (`windows/`).
  if(ARG_WIN_SOURCES AND NOT TARGET nv_${ARG_NAME}_win)
    set(_t "nv_${ARG_NAME}_win")
    add_library(${_t} STATIC EXCLUDE_FROM_ALL ${ARG_WIN_SOURCES})
    add_library(nv::${ARG_NAME}_win ALIAS ${_t})
    set_target_properties(${_t} PROPERTIES
      C_STANDARD 11 C_STANDARD_REQUIRED ON
      CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON
      AUTOMOC OFF)
    target_include_directories(${_t} PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}/windows/include" "${_root_cxx_include}")
    target_compile_options(${_t} PRIVATE
      $<$<COMPILE_LANGUAGE:C>:${_c_warnings}>
      $<$<COMPILE_LANGUAGE:CXX>:${_warnings}>)
    target_link_libraries(${_t} PUBLIC ${_abi})
    if(WIN32 AND ARG_WIN_LIBS)
      target_compile_definitions(${_t} PRIVATE NOMINMAX WIN32_LEAN_AND_MEAN UNICODE _UNICODE)
      target_link_libraries(${_t} PRIVATE ${ARG_WIN_LIBS})
    endif()
    if(ARG_AUTOREGISTER AND WIN32)
      _nv_attach_autoregister(${_t} ${ARG_NAME} win)
    endif()
  endif()

  # Linux OS leaf (`linux/`), shared across GTK4, Qt 6, and `libnv_os_modules` (zero UI toolkit dep).
  if(ARG_LINUX_SOURCES AND NOT TARGET nv_${ARG_NAME}_linux)
    set(_t "nv_${ARG_NAME}_linux")
    add_library(${_t} STATIC EXCLUDE_FROM_ALL ${ARG_LINUX_SOURCES})
    add_library(nv::${ARG_NAME}_linux ALIAS ${_t})
    set_target_properties(${_t} PROPERTIES
      C_STANDARD 11 C_STANDARD_REQUIRED ON
      CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON
      AUTOMOC OFF)
    target_include_directories(${_t} PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}/linux/include" "${_root_cxx_include}")
    target_compile_options(${_t} PRIVATE
      $<$<COMPILE_LANGUAGE:C>:${_c_warnings}>
      $<$<COMPILE_LANGUAGE:CXX>:${_warnings}>)
    target_link_libraries(${_t} PUBLIC ${_abi})
    if(UNIX AND NOT APPLE AND ARG_LINUX_GIO_DEFINE)
      find_package(PkgConfig QUIET)
      if(PkgConfig_FOUND)
        set(_gio_prefix "_NV_LINUX_${ARG_NAME}_GIO")
        pkg_check_modules(${_gio_prefix} QUIET IMPORTED_TARGET gio-unix-2.0)
        if(TARGET PkgConfig::${_gio_prefix})
          target_compile_definitions(${_t} PRIVATE ${ARG_LINUX_GIO_DEFINE}=1)
          target_link_libraries(${_t} PRIVATE PkgConfig::${_gio_prefix})
        endif()
      endif()
    endif()
    if(ARG_AUTOREGISTER AND UNIX AND NOT APPLE)
      _nv_attach_autoregister(${_t} ${ARG_NAME} linux)
    endif()
  endif()

  # GTK4 leaf (`gtk/`).
  if(ARG_GTK_SOURCES AND TARGET PkgConfig::GTK4 AND NOT TARGET nv_${ARG_NAME}_gtk)
    set(_t "nv_${ARG_NAME}_gtk")
    add_library(${_t} STATIC EXCLUDE_FROM_ALL ${ARG_GTK_SOURCES})
    add_library(nv::${ARG_NAME}_gtk ALIAS ${_t})
    set_target_properties(${_t} PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON AUTOMOC OFF)
    target_include_directories(${_t} PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}/gtk/include" "${_root_cxx_include}")
    target_compile_options(${_t} PRIVATE ${_warnings})
    target_link_libraries(${_t} PUBLIC ${_abi} PkgConfig::GTK4)
    if(ARG_AUTOREGISTER)
      _nv_attach_autoregister(${_t} ${ARG_NAME} gtk)
    endif()
  endif()

  # Qt 6 Widgets leaf (`qt/`, Linux display-server / window-attached exceptions only).
  if(ARG_QT_SOURCES AND TARGET Qt6::Widgets AND NOT TARGET nv_${ARG_NAME}_qt)
    set(_t "nv_${ARG_NAME}_qt")
    add_library(${_t} STATIC EXCLUDE_FROM_ALL ${ARG_QT_SOURCES})
    add_library(nv::${ARG_NAME}_qt ALIAS ${_t})
    set_target_properties(${_t} PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON AUTOMOC OFF)
    target_include_directories(${_t} PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}/qt/include" "${_root_cxx_include}")
    target_compile_definitions(${_t} PRIVATE QT_NO_KEYWORDS)
    target_compile_options(${_t} PRIVATE ${_warnings})
    target_link_libraries(${_t} PUBLIC ${_abi} Qt6::Widgets)
    if(ARG_AUTOREGISTER)
      _nv_attach_autoregister(${_t} ${ARG_NAME} qt)
    endif()
  elseif(EXISTS "${CMAKE_CURRENT_SOURCE_DIR}/qt/include" AND NOT EXISTS "${CMAKE_CURRENT_SOURCE_DIR}/qt/CMakeLists.txt" AND TARGET Qt6::Widgets AND NOT TARGET nv_${ARG_NAME}_qt)
    # Header-only Qt leaf (e.g. `linking/qt`'s `QEvent::FileOpen` forwarder over the OS leaf):
    # `nv_link_qt_os_modules` links it next to whichever OS leaf the module resolves to.
    set(_t "nv_${ARG_NAME}_qt")
    add_library(${_t} INTERFACE)
    add_library(nv::${ARG_NAME}_qt ALIAS ${_t})
    target_include_directories(${_t} INTERFACE "${CMAKE_CURRENT_SOURCE_DIR}/qt/include" "${_root_cxx_include}")
    target_link_libraries(${_t} INTERFACE ${_abi} Qt6::Widgets)
  endif()

  # Apple ObjC/ObjC++ leaf (`apple/`).
  get_property(_enabled_langs GLOBAL PROPERTY ENABLED_LANGUAGES)
  if(ARG_APPLE_SOURCES AND APPLE AND "OBJCXX" IN_LIST _enabled_langs AND NOT TARGET nv_${ARG_NAME}_apple)
    set(_t "nv_${ARG_NAME}_apple")
    add_library(${_t} STATIC EXCLUDE_FROM_ALL ${ARG_APPLE_SOURCES})
    add_library(nv::${ARG_NAME}_apple ALIAS ${_t})
    set_target_properties(${_t} PROPERTIES
      OBJC_STANDARD 11 OBJC_STANDARD_REQUIRED ON
      OBJCXX_STANDARD 20 OBJCXX_STANDARD_REQUIRED ON
      AUTOMOC OFF)
    target_include_directories(${_t} PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}/apple/include")
    if(ARG_APPLE_PRIVATE_INCLUDES)
      foreach(_inc IN LISTS ARG_APPLE_PRIVATE_INCLUDES)
        target_include_directories(${_t} PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/${_inc}")
      endforeach()
    endif()
    target_compile_options(${_t} PRIVATE -fobjc-arc ${_warnings})
    target_link_libraries(${_t} PUBLIC ${_abi})
    _nv_link_frameworks(${_t} PUBLIC Foundation ${ARG_APPLE_FRAMEWORKS})
    if(ARG_APPLE_WEAK_FRAMEWORKS)
      _nv_link_weak_frameworks(${_t} PUBLIC ${ARG_APPLE_WEAK_FRAMEWORKS})
    endif()
    if(IOS OR TVOS OR VISIONOS)
      if(ARG_APPLE_FRAMEWORKS_IOS)
        _nv_link_frameworks(${_t} PUBLIC ${ARG_APPLE_FRAMEWORKS_IOS})
      endif()
      if(ARG_APPLE_WEAK_FRAMEWORKS_IOS)
        _nv_link_weak_frameworks(${_t} PUBLIC ${ARG_APPLE_WEAK_FRAMEWORKS_IOS})
      endif()
    elseif(CMAKE_SYSTEM_NAME STREQUAL "Darwin")
      if(ARG_APPLE_FRAMEWORKS_MACOS)
        _nv_link_frameworks(${_t} PUBLIC ${ARG_APPLE_FRAMEWORKS_MACOS})
      endif()
      if(ARG_APPLE_WEAK_FRAMEWORKS_MACOS)
        _nv_link_weak_frameworks(${_t} PUBLIC ${ARG_APPLE_WEAK_FRAMEWORKS_MACOS})
      endif()
    endif()
    if(ARG_AUTOREGISTER)
      _nv_attach_autoregister(${_t} ${ARG_NAME} apple)
    endif()
  endif()

  # Canonical platform-agnostic alias `nv::<name>` resolving to the active OS leaf (or ABI-only).
  if(NOT TARGET nv_${ARG_NAME})
    set(_default_leaf "")
    if(APPLE AND TARGET nv_${ARG_NAME}_apple)
      set(_default_leaf nv::${ARG_NAME}_apple)
    elseif(WIN32 AND TARGET nv_${ARG_NAME}_win)
      set(_default_leaf nv::${ARG_NAME}_win)
    elseif(UNIX AND NOT APPLE)
      if(TARGET nv_${ARG_NAME}_linux)
        set(_default_leaf nv::${ARG_NAME}_linux)
      elseif(TARGET nv_${ARG_NAME}_gtk)
        set(_default_leaf nv::${ARG_NAME}_gtk)
      elseif(TARGET nv_${ARG_NAME}_qt)
        set(_default_leaf nv::${ARG_NAME}_qt)
      endif()
    endif()
    if(_default_leaf)
      add_library(nv_${ARG_NAME} INTERFACE)
      add_library(nv::${ARG_NAME} ALIAS nv_${ARG_NAME})
      target_link_libraries(nv_${ARG_NAME} INTERFACE ${_default_leaf})
    endif()
  endif()
endfunction()

# Declares an opt-in Apple native-view ObjC/ObjC++ leaf (`packages/modules/<cap>/apple/CMakeLists.txt`).
function(nv_define_apple_view_module)
  cmake_parse_arguments(ARG "" "NAME;CAP_DIR" "SOURCES;PUBLIC_INCLUDES;FRAMEWORKS;WEAK_FRAMEWORKS" ${ARGN})
  if(ARG_UNPARSED_ARGUMENTS)
    message(FATAL_ERROR "nv_define_apple_view_module: unexpected arguments: ${ARG_UNPARSED_ARGUMENTS}")
  endif()
  if(NOT ARG_NAME OR NOT ARG_SOURCES)
    message(FATAL_ERROR "nv_define_apple_view_module: NAME and SOURCES are required")
  endif()
  if(NOT ARG_CAP_DIR)
    set(ARG_CAP_DIR "${ARG_NAME}")
  endif()

  nv_ensure_abi_codegen()
  nv_module_warnings(_warnings)
  _nv_mod_get_repo_root(_repo_root)
  set(_t "nv_${ARG_NAME}_apple")
  if(NOT TARGET ${_t})
    if(PROJECT_IS_TOP_LEVEL)
      add_library(${_t} STATIC ${ARG_SOURCES})
    else()
      add_library(${_t} STATIC EXCLUDE_FROM_ALL ${ARG_SOURCES})
    endif()
    add_library(nv::${ARG_NAME}_apple ALIAS ${_t})
    set_target_properties(${_t} PROPERTIES
      C_STANDARD 11 C_STANDARD_REQUIRED ON
      OBJC_STANDARD 11 OBJC_STANDARD_REQUIRED ON
      CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON
      OBJCXX_STANDARD 20 OBJCXX_STANDARD_REQUIRED ON
      AUTOMOC OFF)
    target_include_directories(${_t} PUBLIC
      "${CMAKE_CURRENT_SOURCE_DIR}/include"
      "${_repo_root}/packages/modules/${ARG_CAP_DIR}/cxx/include"
      "${_repo_root}/cxx/include"
      "${_repo_root}/packages/backends/apple/include"
      "${_repo_root}/packages/backends/apple/Sources/NativeViewAppleCore/include")
    if(ARG_PUBLIC_INCLUDES)
      foreach(_inc IN LISTS ARG_PUBLIC_INCLUDES)
        target_include_directories(${_t} PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}/${_inc}")
      endforeach()
    endif()
    target_compile_options(${_t} PRIVATE -fobjc-arc ${_warnings})
    target_link_libraries(${_t} PUBLIC nv::host_cxx)
    _nv_link_frameworks(${_t} PUBLIC Foundation ${ARG_FRAMEWORKS})
    if(ARG_WEAK_FRAMEWORKS)
      _nv_link_weak_frameworks(${_t} PUBLIC ${ARG_WEAK_FRAMEWORKS})
    endif()
    if(IOS OR TVOS OR VISIONOS)
      _nv_link_frameworks(${_t} PUBLIC UIKit)
    elseif(APPLE AND CMAKE_SYSTEM_NAME STREQUAL "Darwin")
      _nv_link_frameworks(${_t} PUBLIC Cocoa)
    endif()
  endif()
endfunction()

# Compile the same providers for SwiftUI and C++ Apple shells. Each provider's
# generated HostRegistration supplies the ops table, cancellation and wire bridge
# just as it does under SwiftPM.
function(nv_prepare_swift_provider name title construct)
  if(NOT APPLE OR NOT CMAKE_GENERATOR MATCHES "Ninja|Xcode")
    return()
  endif()
  _nv_mod_get_repo_root(root)
  nv_ensure_abi_codegen()
  set(abi "${root}/packages/core/host-cxx/include")
  set(swift "${root}/packages/core/host-swift/Sources")
  if(NOT TARGET NativeViewHostAbi)
    foreach(runtime NativeViewHost NativeViewHostAbi)
      file(GLOB_RECURSE sources CONFIGURE_DEPENDS "${swift}/${runtime}/*.swift")
      add_library(${runtime} STATIC EXCLUDE_FROM_ALL ${sources})
      set_target_properties(${runtime} PROPERTIES Swift_LANGUAGE_VERSION 6)
      target_include_directories(${runtime} PUBLIC "${abi}" "${CMAKE_CURRENT_BINARY_DIR}")
    endforeach()
    target_link_libraries(NativeViewHostAbi PUBLIC NativeViewHost)
  endif()
  set(out "${CMAKE_CURRENT_BINARY_DIR}")
  set(module "NativeView${title}Apple")
  set(dir "${out}/include/nv/${name}/apple")
  file(MAKE_DIRECTORY "${dir}")
  file(CONFIGURE OUTPUT "${out}/Registration.generated.swift" CONTENT [=[
import CNvAbi
import NativeViewHost
import NativeViewHostAbi
import Foundation
#if os(iOS)
import UIKit
#else
import AppKit
#endif

@MainActor private var installed: @title@HostRegistration?
@MainActor private var events: DirectEventSinkBox?

@MainActor @_cdecl("nv_@name@_apple_bind")
public func bind(_ reg: NvDirectRegisterOpsFn, _ unregister: NvDirectUnregisterOpsFn?,
                 _ wire: NvDirectRegisterWireBridgeFn?, _ sink: NvDirectEventSink) -> Int32 {
    unbind()
    let box = DirectEventSinkBox(sink)
    let provider = @construct@
    let registration = @title@HostRegistration(provider)
    let result = registration.register(with: reg, unregister: unregister, wireRegister: wire)
    if result >= 0 {
        installed = registration
        events = box
    } else { box.invalidate() }
    return result
}

@MainActor @_cdecl("nv_@name@_apple_unbind")
public func unbind() {
    events?.invalidate()
    events = nil
    installed?.unregister()
    installed = nil
}
]=] @ONLY)
  file(CONFIGURE OUTPUT "${dir}/host.generated.hpp" CONTENT [=[
#pragma once
#include <nv/generated/nv_runtime_abi.generated.h>
namespace nv::@name@ {
extern "C" int32_t nv_@name@_apple_bind(NvDirectRegisterOpsFn, NvDirectUnregisterOpsFn,
                                        NvDirectRegisterWireBridgeFn, NvDirectEventSink);
extern "C" void nv_@name@_apple_unbind();
inline constexpr auto bind_apple = nv_@name@_apple_bind;
inline constexpr auto unbind_apple = nv_@name@_apple_unbind;
}
]=] @ONLY)
  file(GLOB sources CONFIGURE_DEPENDS "${CMAKE_CURRENT_SOURCE_DIR}/apple/Sources/${module}/*.swift")
  set(target "nv_${name}_apple")
  add_library(${target} STATIC EXCLUDE_FROM_ALL ${sources} "${out}/Registration.generated.swift")
  add_library(nv::${name}_apple ALIAS ${target})
  set_target_properties(${target} PROPERTIES Swift_LANGUAGE_VERSION 6 Swift_MODULE_NAME "${module}")
  target_include_directories(${target} PUBLIC "${out}/include" PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/cxx/include")
  target_link_libraries(${target} PUBLIC NativeViewHostAbi)
endfunction()
