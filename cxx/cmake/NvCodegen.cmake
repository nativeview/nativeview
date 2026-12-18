# Shared CMake helper: keeps the generated host ABI headers (`nv codegen abi` ->
# `packages/core/host-cxx/include/nv/generated/`) fresh relative to their inputs (`nativeview-abi`,
# `nativeview-tables` tables, the codegen crate and its Askama templates), and adds the
# static `nv::host_cxx` runtime target that carries them.
#
# Usage:
#   include("${CMAKE_CURRENT_LIST_DIR}/../cmake/NvCodegen.cmake")
#   nv_ensure_abi_codegen()
#   target_link_libraries(my_target PRIVATE nv::host_cxx)
#
# Opt out (e.g. cross-compile environments without Cargo where headers were pre-generated):
#   -DNV_SKIP_CODEGEN=ON
# Packaged SDKs with `sdk-manifest.json` (`"prebuilt_codegen": true`) enable `NV_SKIP_CODEGEN=ON`
# automatically, validate pre-materialized core headers, and keep the SDK directory read-only.

include_guard(GLOBAL)

option(NV_SKIP_CODEGEN "Skip automatic nativeview-xtask ABI codegen during CMake configure" OFF)

function(_nv_detect_prebuilt_codegen_sdk repo_root out_is_prebuilt out_sdk_root)
  set(_candidates "${repo_root}")
  if(DEFINED NV_SDK_ROOT AND NOT "${NV_SDK_ROOT}" STREQUAL "")
    list(APPEND _candidates "${NV_SDK_ROOT}")
  endif()
  if(DEFINED ENV{NV_SDK_ROOT} AND NOT "$ENV{NV_SDK_ROOT}" STREQUAL "")
    list(APPEND _candidates "$ENV{NV_SDK_ROOT}")
  endif()
  list(REMOVE_DUPLICATES _candidates)

  foreach(_cand IN LISTS _candidates)
    set(_manifest "${_cand}/sdk-manifest.json")
    if(EXISTS "${_manifest}")
      file(READ "${_manifest}" _manifest_json)
      string(JSON _prebuilt_type ERROR_VARIABLE _type_err TYPE "${_manifest_json}" prebuilt_codegen)
      string(JSON _prebuilt_val ERROR_VARIABLE _val_err GET "${_manifest_json}" prebuilt_codegen)
      if(NOT _type_err AND NOT _val_err AND _prebuilt_type STREQUAL "BOOLEAN" AND _prebuilt_val)
        set(${out_is_prebuilt} TRUE PARENT_SCOPE)
        set(${out_sdk_root} "${_cand}" PARENT_SCOPE)
        return()
      endif()
    endif()
  endforeach()

  set(${out_is_prebuilt} FALSE PARENT_SCOPE)
  set(${out_sdk_root} "" PARENT_SCOPE)
endfunction()

function(nv_ensure_abi_codegen)
  get_filename_component(_nv_repo_root "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/../.." ABSOLUTE)
  get_property(_nv_codegen_done GLOBAL PROPERTY NV_ABI_CODEGEN_DONE)

  _nv_detect_prebuilt_codegen_sdk("${_nv_repo_root}" _nv_prebuilt_sdk _nv_detected_sdk_root)
  if(_nv_prebuilt_sdk)
    set(NV_SKIP_CODEGEN ON CACHE BOOL "Skip automatic nativeview-xtask ABI codegen during CMake configure" FORCE)
    set(_nv_prebuilt_core_headers
      "${_nv_repo_root}/packages/core/host-cxx/include/nv/generated/nv_abi.generated.h"
      "${_nv_repo_root}/packages/core/host-cxx/include/nv/generated/nv_runtime_abi.generated.h"
      "${_nv_repo_root}/packages/core/host-cxx/include/nv/generated/nv_wire_c11.generated.h"
      "${_nv_repo_root}/packages/core/host-cxx/include/nv/generated/nv_tables.generated.h"
      "${_nv_repo_root}/packages/core/host-cxx/include/nv/generated/nv_scene_facts.generated.hpp"
    )
    set(_nv_missing_prebuilt)
    foreach(_hdr IN LISTS _nv_prebuilt_core_headers)
      if(NOT EXISTS "${_hdr}")
        list(APPEND _nv_missing_prebuilt "${_hdr}")
      endif()
    endforeach()
    if(_nv_missing_prebuilt)
      string(JOIN "\n  " _nv_missing_str ${_nv_missing_prebuilt})
      message(FATAL_ERROR
        "NvCodegen.cmake: ${_nv_detected_sdk_root}/sdk-manifest.json declares \"prebuilt_codegen\": true, "
        "but required pre-materialized header(s) are missing:\n  ${_nv_missing_str}"
      )
    endif()
    if(NOT _nv_codegen_done)
      message(STATUS "NV codegen: prebuilt SDK detected (${_nv_detected_sdk_root}/sdk-manifest.json); NV_SKIP_CODEGEN=ON")
    endif()
    set_property(GLOBAL PROPERTY NV_ABI_CODEGEN_DONE TRUE)
    _nv_add_host_cxx("${_nv_repo_root}")
    return()
  endif()

  if(NV_SKIP_CODEGEN OR _nv_codegen_done)
    _nv_add_host_cxx("${_nv_repo_root}")
    return()
  endif()

  set(_nv_generated_headers
    "${_nv_repo_root}/packages/core/host-cxx/include/nv/generated/nv_abi.generated.h"
    "${_nv_repo_root}/packages/core/host-cxx/include/nv/generated/nv_runtime_abi.generated.h"
    "${_nv_repo_root}/packages/core/host-cxx/include/nv/generated/nv_wire_c11.generated.h"
    "${_nv_repo_root}/packages/core/host-cxx/include/nv/generated/nv_tables.generated.h"
    "${_nv_repo_root}/packages/core/host-cxx/include/nv/generated/nv_jni_frame.generated.hpp"
    "${_nv_repo_root}/packages/core/host-cxx/include/nv/generated/nv_java_contract.generated.hpp"
    "${_nv_repo_root}/cxx/cmake/NvAndroidDirectJni.generated.cmake"
    "${_nv_repo_root}/cxx/cmake/NvModuleCatalog.generated.cmake"
    "${_nv_repo_root}/packages/modules/canvas/cxx/include/nv/canvas/nv_draw_list.generated.hpp"
    "${_nv_repo_root}/packages/modules/svg/cxx/include/nv/svg/nv_svg_picture.generated.hpp"
    "${_nv_repo_root}/packages/modules/charts/cxx/include/nv/charts/nv_chart_spec.generated.hpp"
    "${_nv_repo_root}/packages/modules/svg/cxx/include/nv/svg/nv_svg_tables.generated.h"
    "${_nv_repo_root}/packages/core/host-cxx/tests/hash_vectors.generated.h"
    "${_nv_repo_root}/packages/modules/canvas/cxx/include/nv/canvas/nv_canvas_tables.generated.h"
    "${_nv_repo_root}/packages/modules/glass/cxx/include/nv/glass/nv_glass_tables.generated.h"
    "${_nv_repo_root}/packages/modules/glass/cxx/include/nv/glass/nv_glass_policy.generated.h"
    "${_nv_repo_root}/packages/modules/video/cxx/include/nv/video/nv_video_tables.generated.h"
    "${_nv_repo_root}/packages/modules/webview/cxx/include/nv/webview/nv_webview_tables.generated.h"
    "${_nv_repo_root}/packages/modules/camera/cxx/include/nv/camera/nv_camera_tables.generated.h"
    "${_nv_repo_root}/packages/modules/gauge/cxx/include/nv/gauge/nv_gauge_tables.generated.h"
    "${_nv_repo_root}/packages/modules/progress/cxx/include/nv/progress/nv_progress_tables.generated.h"
    "${_nv_repo_root}/packages/modules/date-text/cxx/include/nv/date_text/nv_date_text_tables.generated.h"
    "${_nv_repo_root}/packages/modules/toggle/cxx/include/nv/toggle/nv_toggle_tables.generated.h"
    "${_nv_repo_root}/packages/modules/widgets/cxx/include/nv/widgets/nv_widgets_tables.generated.h"
    "${_nv_repo_root}/packages/modules/clipboard/cxx/include/nv/clipboard/ClipboardHybridAbi.generated.h"
    "${_nv_repo_root}/packages/modules/clipboard/cxx/include/nv/clipboard/ClipboardHybridSpec.generated.hpp"
    "${_nv_repo_root}/packages/modules/clipboard/cxx/include/nv/clipboard/ClipboardHybridWire.generated.h"
    "${_nv_repo_root}/packages/modules/filesystem/cxx/include/nv/filesystem/FilesystemHybridAbi.generated.h"
    "${_nv_repo_root}/packages/modules/filesystem/cxx/include/nv/filesystem/FilesystemHybridSpec.generated.hpp"
    "${_nv_repo_root}/packages/modules/filesystem/cxx/include/nv/filesystem/FilesystemHybridWire.generated.h"
    "${_nv_repo_root}/packages/modules/secure-store/cxx/include/nv/secure_store/SecureStoreHybridAbi.generated.h"
    "${_nv_repo_root}/packages/modules/secure-store/cxx/include/nv/secure_store/SecureStoreHybridSpec.generated.hpp"
    "${_nv_repo_root}/packages/modules/secure-store/cxx/include/nv/secure_store/SecureStoreHybridWire.generated.h"
    "${_nv_repo_root}/packages/modules/linking/cxx/include/nv/linking/LinkingHybridAbi.generated.h"
    "${_nv_repo_root}/packages/modules/linking/cxx/include/nv/linking/LinkingHybridSpec.generated.hpp"
    "${_nv_repo_root}/packages/modules/linking/cxx/include/nv/linking/LinkingHybridWire.generated.h"
    "${_nv_repo_root}/packages/modules/system-env/cxx/include/nv/system_env/SystemEnvHybridAbi.generated.h"
    "${_nv_repo_root}/packages/modules/system-env/cxx/include/nv/system_env/SystemEnvHybridSpec.generated.hpp"
    "${_nv_repo_root}/packages/modules/system-env/cxx/include/nv/system_env/SystemEnvHybridWire.generated.h"
    "${_nv_repo_root}/packages/modules/haptics/cxx/include/nv/haptics/HapticsHybridAbi.generated.h"
    "${_nv_repo_root}/packages/modules/haptics/cxx/include/nv/haptics/HapticsHybridSpec.generated.hpp"
    "${_nv_repo_root}/packages/modules/haptics/cxx/include/nv/haptics/HapticsHybridWire.generated.h"
    "${_nv_repo_root}/packages/modules/desktop-menu/cxx/include/nv/desktop_menu/DesktopMenuHybridAbi.generated.h"
    "${_nv_repo_root}/packages/modules/desktop-menu/cxx/include/nv/desktop_menu/DesktopMenuHybridSpec.generated.hpp"
    "${_nv_repo_root}/packages/modules/desktop-menu/cxx/include/nv/desktop_menu/DesktopMenuHybridWire.generated.h"
    "${_nv_repo_root}/packages/modules/desktop-menu/cxx/include/nv/desktop_menu/nv_desktop_menu_core_abi.generated.h"
    "${_nv_repo_root}/packages/modules/layout-yoga/cxx/include/nv/layout_yoga/nv_shim_abi.generated.h"
    "${_nv_repo_root}/packages/modules/accessibility/windows/include/nv/accessibility/windows/nv_a11y_win_action_abi.generated.h"
    "${_nv_repo_root}/packages/modules/storage/cxx/include/nv/storage/StorageHybridAbi.generated.h"
    "${_nv_repo_root}/packages/modules/storage/cxx/include/nv/storage/StorageHybridSpec.generated.hpp"
    "${_nv_repo_root}/packages/modules/storage/cxx/include/nv/storage/StorageHybridWire.generated.h"
    "${_nv_repo_root}/packages/modules/camera/cxx/include/nv/camera/CameraHybridAbi.generated.h"
    "${_nv_repo_root}/packages/modules/camera/cxx/include/nv/camera/CameraHybridSpec.generated.hpp"
    "${_nv_repo_root}/packages/modules/camera/cxx/include/nv/camera/CameraHybridWire.generated.h"
    "${_nv_repo_root}/packages/modules/camera/cxx/include/nv/camera/nv_camera_policy.generated.h"
    "${_nv_repo_root}/packages/modules/app-scene/cxx/include/nv/app_scene/nv_app_scene_policy.generated.h"
    "${_nv_repo_root}/packages/modules/app-scene/cxx/include/nv/app_scene/AppSceneHybridAbi.generated.h"
    "${_nv_repo_root}/packages/modules/app-scene/cxx/include/nv/app_scene/AppSceneHybridSpec.generated.hpp"
    "${_nv_repo_root}/packages/modules/app-scene/cxx/include/nv/app_scene/AppSceneHybridWire.generated.h"
    "${_nv_repo_root}/packages/modules/app-scene/cxx/include/nv/app_scene/nv_app_scene_surface_policy.generated.h"
    "${_nv_repo_root}/packages/modules/video/cxx/include/nv/video/VideoHybridAbi.generated.h"
    "${_nv_repo_root}/packages/modules/video/cxx/include/nv/video/VideoHybridSpec.generated.hpp"
    "${_nv_repo_root}/packages/modules/video/cxx/include/nv/video/VideoHybridWire.generated.h"
    "${_nv_repo_root}/packages/modules/video/cxx/include/nv/video/nv_video_policy.generated.h"
    "${_nv_repo_root}/packages/modules/webview/cxx/include/nv/webview/WebviewHybridAbi.generated.h"
    "${_nv_repo_root}/packages/modules/webview/cxx/include/nv/webview/WebviewHybridSpec.generated.hpp"
    "${_nv_repo_root}/packages/modules/webview/cxx/include/nv/webview/WebviewHybridWire.generated.h"
    "${_nv_repo_root}/packages/modules/webview/cxx/include/nv/webview/nv_webview_policy.generated.h"
    "${_nv_repo_root}/packages/modules/widgets/cxx/include/nv/widgets/WidgetsHybridAbi.generated.h"
    "${_nv_repo_root}/packages/modules/widgets/cxx/include/nv/widgets/WidgetsHybridSpec.generated.hpp"
    "${_nv_repo_root}/packages/modules/widgets/cxx/include/nv/widgets/WidgetsHybridWire.generated.h"
  )
  # `codegen abi` leaves unchanged files untouched, so freshness is judged against this stamp,
  # written after every successful run, never against the outputs' timestamps.
  set(_nv_stamp "${CMAKE_BINARY_DIR}/nv_abi_codegen.stamp")

  set(_nv_needs_codegen FALSE)
  set(_nv_reason "")
  foreach(_hdr IN LISTS _nv_generated_headers)
    if(NOT EXISTS "${_hdr}")
      set(_nv_needs_codegen TRUE)
      set(_nv_reason "missing ${_hdr}")
      break()
    endif()
  endforeach()
  if(NOT _nv_needs_codegen AND NOT EXISTS "${_nv_stamp}")
    set(_nv_needs_codegen TRUE)
    set(_nv_reason "first configure of this build tree")
  endif()

  if(NOT _nv_needs_codegen)
    file(GLOB_RECURSE _nv_abi_sources
      "${_nv_repo_root}/packages/core/abi/src/*.rs"
      "${_nv_repo_root}/packages/core/abi-macros/src/*.rs"
      "${_nv_repo_root}/packages/core/codec/src/*.rs"
      "${_nv_repo_root}/packages/core/hash/src/*.rs"
      "${_nv_repo_root}/packages/core/store/src/value.rs"
      "${_nv_repo_root}/packages/core/store/src/table.rs"
      "${_nv_repo_root}/packages/core/components/src/*.rs"
      "${_nv_repo_root}/packages/modules/canvas/src/*.rs"
      "${_nv_repo_root}/packages/modules/charts/src/*.rs"
      "${_nv_repo_root}/packages/modules/svg/src/*.rs"
      "${_nv_repo_root}/packages/modules/glass/src/*.rs"
      "${_nv_repo_root}/packages/modules/video/src/*.rs"
      "${_nv_repo_root}/packages/modules/webview/src/*.rs"
      "${_nv_repo_root}/packages/modules/camera/src/*.rs"
      "${_nv_repo_root}/packages/modules/gauge/src/*.rs"
      "${_nv_repo_root}/packages/modules/progress/src/*.rs"
      "${_nv_repo_root}/packages/modules/date-text/src/*.rs"
      "${_nv_repo_root}/packages/modules/toggle/src/*.rs"
      "${_nv_repo_root}/packages/modules/widgets/src/*.rs"
      "${_nv_repo_root}/packages/modules/desktop-menu/src/c_abi.rs"
      "${_nv_repo_root}/packages/modules/layout-yoga/src/ffi.rs"
      "${_nv_repo_root}/packages/modules/accessibility/windows/src/action.rs"
      "${_nv_repo_root}/packages/modules/*/src/spec.rs"
      "${_nv_repo_root}/packages/modules/*/Cargo.toml"
      "${_nv_repo_root}/packages/modules/*/*/Cargo.toml"
      "${_nv_repo_root}/packages/core/hybrid-spec/src/*.rs"
      "${_nv_repo_root}/packages/core/codegen/src/*.rs"
      "${_nv_repo_root}/packages/core/codegen/templates/*"
      "${_nv_repo_root}/packages/tools/abi-codegen/build.rs"
      "${_nv_repo_root}/packages/tools/abi-codegen/src/*.rs"
      "${_nv_repo_root}/packages/tools/xtask/build.rs"
      "${_nv_repo_root}/packages/tools/xtask/src/codegen/*.rs"
      "${_nv_repo_root}/packages/tools/xtask/src/policy_registry.rs"
    )
    foreach(_src IN LISTS _nv_abi_sources)
      if("${_src}" IS_NEWER_THAN "${_nv_stamp}")
        set(_nv_needs_codegen TRUE)
        set(_nv_reason "${_src} changed since the last codegen")
        break()
      endif()
    endforeach()
  endif()

  find_program(_nv_cargo_bin cargo
    HINTS
      "$ENV{CARGO_HOME}/bin"
      "$ENV{HOME}/.cargo/bin"
      "$ENV{USERPROFILE}/.cargo/bin"
  )

  if(_nv_needs_codegen)
    if(NOT _nv_cargo_bin)
      message(FATAL_ERROR
        "NV generated host ABI headers need regeneration (${_nv_reason}), "
        "but 'cargo' was not found. Run 'cargo run --locked -p nativeview-xtask -- codegen abi' "
        "from ${_nv_repo_root} or pass -DNV_SKIP_CODEGEN=ON."
      )
    endif()

    message(STATUS "NV codegen: running 'cargo run --locked -p nativeview-xtask -- codegen abi' (${_nv_reason})")
    execute_process(
      COMMAND "${_nv_cargo_bin}" run --locked -p nativeview-xtask -- codegen abi
      WORKING_DIRECTORY "${_nv_repo_root}"
      RESULT_VARIABLE _nv_codegen_rc
    )
    if(NOT _nv_codegen_rc EQUAL 0)
      message(FATAL_ERROR
        "Automatic NV ABI codegen failed with exit code ${_nv_codegen_rc}. "
        "Run 'cargo run --locked -p nativeview-xtask -- codegen abi' manually to inspect."
      )
    endif()
    file(TOUCH "${_nv_stamp}")
  endif()

  if(_nv_cargo_bin AND NOT TARGET nv_codegen_abi)
    add_custom_target(nv_codegen_abi
      COMMAND "${_nv_cargo_bin}" run --locked -p nativeview-xtask -- codegen abi
      COMMAND "${CMAKE_COMMAND}" -E touch "${_nv_stamp}"
      WORKING_DIRECTORY "${_nv_repo_root}"
      COMMENT "Regenerating NV host ABI / table / XXH64 vector files"
      VERBATIM
    )
  endif()

  set_property(GLOBAL PROPERTY NV_ABI_CODEGEN_DONE TRUE)
  _nv_add_host_cxx("${_nv_repo_root}")
endfunction()

# Adds the static `nv::host_cxx` runtime (after codegen, so its generated headers exist).
function(_nv_add_host_cxx repo_root)
  if(NOT TARGET nv::host_cxx)
    add_subdirectory("${repo_root}/packages/core/host-cxx" "${CMAKE_BINARY_DIR}/nv_host_cxx")
  endif()
endfunction()
