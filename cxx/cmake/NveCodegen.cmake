# Shared CMake helper: keeps the generated host ABI headers (`nve codegen abi` ->
# `packages/core/host-cxx/include/nve/generated/`) fresh relative to their inputs (`nve-abi`,
# `nve-tables` tables, the codegen crate and its Askama templates), and adds the
# static `nve::host_cxx` runtime target that carries them.
#
# Usage:
#   include("${CMAKE_CURRENT_LIST_DIR}/../cmake/NveCodegen.cmake")
#   nve_ensure_abi_codegen()
#   target_link_libraries(my_target PRIVATE nve::host_cxx)
#
# Opt out (e.g. cross-compile environments without Cargo where headers were pre-generated):
#   -DNVE_SKIP_CODEGEN=ON

include_guard(GLOBAL)

option(NVE_SKIP_CODEGEN "Skip automatic nve-cli ABI codegen during CMake configure" OFF)

function(nve_ensure_abi_codegen)
  get_filename_component(_nve_repo_root "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/../.." ABSOLUTE)
  get_property(_nve_codegen_done GLOBAL PROPERTY NVE_ABI_CODEGEN_DONE)
  if(NVE_SKIP_CODEGEN OR _nve_codegen_done)
    _nve_add_host_cxx("${_nve_repo_root}")
    return()
  endif()

  set(_nve_generated_headers
    "${_nve_repo_root}/packages/core/host-cxx/include/nve/generated/nve_abi.generated.h"
    "${_nve_repo_root}/packages/core/host-cxx/include/nve/generated/nve_runtime_abi.generated.h"
    "${_nve_repo_root}/packages/core/host-cxx/include/nve/generated/nve_wire_c11.generated.h"
    "${_nve_repo_root}/packages/core/host-cxx/include/nve/generated/nve_tables.generated.h"
    "${_nve_repo_root}/packages/core/host-cxx/include/nve/generated/nve_draw_list.generated.hpp"
    "${_nve_repo_root}/packages/core/host-cxx/include/nve/generated/nve_svg_picture.generated.hpp"
    "${_nve_repo_root}/packages/modules/svg/cxx/include/nve/svg/nve_svg_tables.generated.h"
    "${_nve_repo_root}/packages/core/host-cxx/tests/hash_vectors.generated.h"
    "${_nve_repo_root}/packages/modules/canvas/cxx/include/nve/canvas/nve_canvas_tables.generated.h"
    "${_nve_repo_root}/packages/modules/blur/cxx/include/nve/blur/nve_blur_tables.generated.h"
    "${_nve_repo_root}/packages/modules/video/cxx/include/nve/video/nve_video_tables.generated.h"
    "${_nve_repo_root}/packages/modules/webview/cxx/include/nve/webview/nve_webview_tables.generated.h"
    "${_nve_repo_root}/packages/modules/camera/cxx/include/nve/camera/nve_camera_tables.generated.h"
    "${_nve_repo_root}/packages/modules/gauge/cxx/include/nve/gauge/nve_gauge_tables.generated.h"
    "${_nve_repo_root}/packages/modules/progress/cxx/include/nve/progress/nve_progress_tables.generated.h"
    "${_nve_repo_root}/packages/modules/date-text/cxx/include/nve/date_text/nve_date_text_tables.generated.h"
    "${_nve_repo_root}/packages/modules/toggle/cxx/include/nve/toggle/nve_toggle_tables.generated.h"
    "${_nve_repo_root}/packages/modules/widgets/cxx/include/nve/widgets/nve_widgets_tables.generated.h"
    "${_nve_repo_root}/packages/modules/clipboard/cxx/include/nve/clipboard/ClipboardHybridAbi.generated.h"
    "${_nve_repo_root}/packages/modules/clipboard/cxx/include/nve/clipboard/ClipboardHybridSpec.generated.hpp"
    "${_nve_repo_root}/packages/modules/clipboard/cxx/include/nve/clipboard/ClipboardHybridWire.generated.h"
    "${_nve_repo_root}/packages/modules/filesystem/cxx/include/nve/filesystem/FilesystemHybridAbi.generated.h"
    "${_nve_repo_root}/packages/modules/filesystem/cxx/include/nve/filesystem/FilesystemHybridSpec.generated.hpp"
    "${_nve_repo_root}/packages/modules/filesystem/cxx/include/nve/filesystem/FilesystemHybridWire.generated.h"
    "${_nve_repo_root}/packages/modules/secure-store/cxx/include/nve/secure_store/SecureStoreHybridAbi.generated.h"
    "${_nve_repo_root}/packages/modules/secure-store/cxx/include/nve/secure_store/SecureStoreHybridSpec.generated.hpp"
    "${_nve_repo_root}/packages/modules/secure-store/cxx/include/nve/secure_store/SecureStoreHybridWire.generated.h"
    "${_nve_repo_root}/packages/modules/linking/cxx/include/nve/linking/LinkingHybridAbi.generated.h"
    "${_nve_repo_root}/packages/modules/linking/cxx/include/nve/linking/LinkingHybridSpec.generated.hpp"
    "${_nve_repo_root}/packages/modules/linking/cxx/include/nve/linking/LinkingHybridWire.generated.h"
    "${_nve_repo_root}/packages/modules/system-env/cxx/include/nve/system_env/SystemEnvHybridAbi.generated.h"
    "${_nve_repo_root}/packages/modules/system-env/cxx/include/nve/system_env/SystemEnvHybridSpec.generated.hpp"
    "${_nve_repo_root}/packages/modules/system-env/cxx/include/nve/system_env/SystemEnvHybridWire.generated.h"
    "${_nve_repo_root}/packages/modules/haptics/cxx/include/nve/haptics/HapticsHybridAbi.generated.h"
    "${_nve_repo_root}/packages/modules/haptics/cxx/include/nve/haptics/HapticsHybridSpec.generated.hpp"
    "${_nve_repo_root}/packages/modules/haptics/cxx/include/nve/haptics/HapticsHybridWire.generated.h"
    "${_nve_repo_root}/packages/modules/desktop-menu/cxx/include/nve/desktop_menu/DesktopMenuHybridAbi.generated.h"
    "${_nve_repo_root}/packages/modules/desktop-menu/cxx/include/nve/desktop_menu/DesktopMenuHybridSpec.generated.hpp"
    "${_nve_repo_root}/packages/modules/desktop-menu/cxx/include/nve/desktop_menu/DesktopMenuHybridWire.generated.h"
    "${_nve_repo_root}/packages/modules/storage/cxx/include/nve/storage/StorageHybridAbi.generated.h"
    "${_nve_repo_root}/packages/modules/storage/cxx/include/nve/storage/StorageHybridSpec.generated.hpp"
    "${_nve_repo_root}/packages/modules/storage/cxx/include/nve/storage/StorageHybridWire.generated.h"
    "${_nve_repo_root}/packages/modules/camera/cxx/include/nve/camera/CameraHybridAbi.generated.h"
    "${_nve_repo_root}/packages/modules/camera/cxx/include/nve/camera/CameraHybridSpec.generated.hpp"
    "${_nve_repo_root}/packages/modules/camera/cxx/include/nve/camera/CameraHybridWire.generated.h"
    "${_nve_repo_root}/packages/modules/camera/cxx/include/nve/camera/nve_camera_policy.generated.h"
    "${_nve_repo_root}/packages/core/host-cxx/include/nve/generated/nve_app_scene_policy.generated.h"
    "${_nve_repo_root}/packages/modules/app-scene/cxx/include/nve/app_scene/AppSceneHybridAbi.generated.h"
    "${_nve_repo_root}/packages/modules/app-scene/cxx/include/nve/app_scene/AppSceneHybridSpec.generated.hpp"
    "${_nve_repo_root}/packages/modules/app-scene/cxx/include/nve/app_scene/AppSceneHybridWire.generated.h"
    "${_nve_repo_root}/packages/modules/app-scene/cxx/include/nve/app_scene/nve_app_scene_surface_policy.generated.h"
    "${_nve_repo_root}/packages/modules/video/cxx/include/nve/video/VideoHybridAbi.generated.h"
    "${_nve_repo_root}/packages/modules/video/cxx/include/nve/video/VideoHybridSpec.generated.hpp"
    "${_nve_repo_root}/packages/modules/video/cxx/include/nve/video/VideoHybridWire.generated.h"
    "${_nve_repo_root}/packages/modules/video/cxx/include/nve/video/nve_video_policy.generated.h"
    "${_nve_repo_root}/packages/modules/webview/cxx/include/nve/webview/WebviewHybridAbi.generated.h"
    "${_nve_repo_root}/packages/modules/webview/cxx/include/nve/webview/WebviewHybridSpec.generated.hpp"
    "${_nve_repo_root}/packages/modules/webview/cxx/include/nve/webview/WebviewHybridWire.generated.h"
    "${_nve_repo_root}/packages/modules/webview/cxx/include/nve/webview/nve_webview_policy.generated.h"
    "${_nve_repo_root}/packages/modules/widgets/cxx/include/nve/widgets/WidgetsHybridAbi.generated.h"
    "${_nve_repo_root}/packages/modules/widgets/cxx/include/nve/widgets/WidgetsHybridSpec.generated.hpp"
    "${_nve_repo_root}/packages/modules/widgets/cxx/include/nve/widgets/WidgetsHybridWire.generated.h"
  )
  # `codegen abi` leaves unchanged files untouched, so freshness is judged against this stamp,
  # written after every successful run, never against the outputs' timestamps.
  set(_nve_stamp "${CMAKE_BINARY_DIR}/nve_abi_codegen.stamp")

  set(_nve_needs_codegen FALSE)
  set(_nve_reason "")
  foreach(_hdr IN LISTS _nve_generated_headers)
    if(NOT EXISTS "${_hdr}")
      set(_nve_needs_codegen TRUE)
      set(_nve_reason "missing ${_hdr}")
      break()
    endif()
  endforeach()
  if(NOT _nve_needs_codegen AND NOT EXISTS "${_nve_stamp}")
    set(_nve_needs_codegen TRUE)
    set(_nve_reason "first configure of this build tree")
  endif()

  if(NOT _nve_needs_codegen)
    file(GLOB_RECURSE _nve_abi_sources
      "${_nve_repo_root}/packages/core/abi/src/*.rs"
      "${_nve_repo_root}/packages/core/abi-macros/src/*.rs"
      "${_nve_repo_root}/packages/core/codec/src/*.rs"
      "${_nve_repo_root}/packages/core/hash/src/*.rs"
      "${_nve_repo_root}/packages/core/store/src/value.rs"
      "${_nve_repo_root}/packages/core/store/src/table.rs"
      "${_nve_repo_root}/packages/core/components/src/*.rs"
      "${_nve_repo_root}/packages/modules/canvas/src/*.rs"
      "${_nve_repo_root}/packages/modules/charts/src/*.rs"
      "${_nve_repo_root}/packages/modules/svg/src/*.rs"
      "${_nve_repo_root}/packages/modules/blur/src/*.rs"
      "${_nve_repo_root}/packages/modules/video/src/*.rs"
      "${_nve_repo_root}/packages/modules/webview/src/*.rs"
      "${_nve_repo_root}/packages/modules/camera/src/*.rs"
      "${_nve_repo_root}/packages/modules/gauge/src/*.rs"
      "${_nve_repo_root}/packages/modules/progress/src/*.rs"
      "${_nve_repo_root}/packages/modules/date-text/src/*.rs"
      "${_nve_repo_root}/packages/modules/toggle/src/*.rs"
      "${_nve_repo_root}/packages/modules/widgets/src/*.rs"
      "${_nve_repo_root}/packages/modules/*/src/spec.rs"
      "${_nve_repo_root}/packages/modules/*/Cargo.toml"
      "${_nve_repo_root}/packages/core/hybrid-spec/src/*.rs"
      "${_nve_repo_root}/packages/core/codegen/src/*.rs"
      "${_nve_repo_root}/packages/core/codegen/templates/*"
      "${_nve_repo_root}/packages/tools/cli/build.rs"
      "${_nve_repo_root}/packages/tools/cli/src/codegen/*.rs"
      "${_nve_repo_root}/packages/tools/cli/src/policy_registry.rs"
    )
    foreach(_src IN LISTS _nve_abi_sources)
      if("${_src}" IS_NEWER_THAN "${_nve_stamp}")
        set(_nve_needs_codegen TRUE)
        set(_nve_reason "${_src} changed since the last codegen")
        break()
      endif()
    endforeach()
  endif()

  find_program(_nve_cargo_bin cargo
    HINTS
      "$ENV{CARGO_HOME}/bin"
      "$ENV{HOME}/.cargo/bin"
      "$ENV{USERPROFILE}/.cargo/bin"
  )

  if(_nve_needs_codegen)
    if(NOT _nve_cargo_bin)
      message(FATAL_ERROR
        "NVE generated host ABI headers need regeneration (${_nve_reason}), "
        "but 'cargo' was not found. Run 'cargo run --locked -p nve-cli -- codegen abi' "
        "from ${_nve_repo_root} or pass -DNVE_SKIP_CODEGEN=ON."
      )
    endif()

    message(STATUS "NVE codegen: running 'cargo run --locked -p nve-cli -- codegen abi' (${_nve_reason})")
    execute_process(
      COMMAND "${_nve_cargo_bin}" run --locked -p nve-cli -- codegen abi
      WORKING_DIRECTORY "${_nve_repo_root}"
      RESULT_VARIABLE _nve_codegen_rc
    )
    if(NOT _nve_codegen_rc EQUAL 0)
      message(FATAL_ERROR
        "Automatic NVE ABI codegen failed with exit code ${_nve_codegen_rc}. "
        "Run 'cargo run --locked -p nve-cli -- codegen abi' manually to inspect."
      )
    endif()
    file(TOUCH "${_nve_stamp}")
  endif()

  if(_nve_cargo_bin AND NOT TARGET nve_codegen_abi)
    add_custom_target(nve_codegen_abi
      COMMAND "${_nve_cargo_bin}" run --locked -p nve-cli -- codegen abi
      COMMAND "${CMAKE_COMMAND}" -E touch "${_nve_stamp}"
      WORKING_DIRECTORY "${_nve_repo_root}"
      COMMENT "Regenerating NVE host ABI / table / XXH64 vector files"
      VERBATIM
    )
  endif()

  set_property(GLOBAL PROPERTY NVE_ABI_CODEGEN_DONE TRUE)
  _nve_add_host_cxx("${_nve_repo_root}")
endfunction()

# Adds the static `nve::host_cxx` runtime (after codegen, so its generated headers exist).
function(_nve_add_host_cxx repo_root)
  if(NOT TARGET nve::host_cxx)
    add_subdirectory("${repo_root}/packages/core/host-cxx" "${CMAKE_BINARY_DIR}/nve_host_cxx")
  endif()
endfunction()
