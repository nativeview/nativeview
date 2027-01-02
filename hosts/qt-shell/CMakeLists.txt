cmake_minimum_required(VERSION 3.24)
project(nv_qt_shell LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_AUTOMOC ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

# Default desktop shell modules (override with -DNV_MODULES="" for zero-plugin builds).
set(NV_MODULES "image;text-input;button;svg;canvas;glass;lottie;particles;gpu-canvas;shader;toggle;checkbox;slider;select;date-picker;segmented-control;color-picker;time-picker;stepper;gauge;progress;date-text;charts;notifications;share;web-auth;webview;video" CACHE STRING "Semicolon-separated NV modules linked into nv-qt-shell")

include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NvDesktopToolkits.cmake")
nv_enable_apple_objc_if_needed()
nv_find_qt6()

include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NvHostStack.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NvOsModules.cmake")

add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/backends/qt"
  "${CMAKE_BINARY_DIR}/nv_backend_qt"
)

add_executable(nv_qt_shell main.cpp)
nv_set_desktop_warnings(nv_qt_shell QT_MSVC)
target_link_libraries(nv_qt_shell PRIVATE nv::backend_qt)
nv_link_qt_os_modules(nv_qt_shell)
option(NV_ENABLE_OTA_GUEST "Link nativeview-guest-wasm OTA guest runner when updater is enabled" ON)
nv_module_enabled(_nv_has_updater updater)
if(_nv_has_updater AND TARGET nv_updater_cabi)
  target_compile_definitions(nv_qt_shell PRIVATE NV_HAS_UPDATER=1)
  target_link_libraries(nv_qt_shell PRIVATE nv::updater_cabi)
  nv_updater_apply_linux_rpath(nv_qt_shell)
  get_target_property(_nv_upd_type nv_updater_cabi TYPE)
  if(_nv_upd_type STREQUAL "SHARED_LIBRARY")
    add_custom_command(TARGET nv_qt_shell POST_BUILD
      COMMAND "${CMAKE_COMMAND}" -E copy_if_different
        "$<TARGET_FILE:nv::updater_cabi>"
        "$<TARGET_FILE_DIR:nv_qt_shell>"
      COMMENT "Staging libnativeview_updater alongside nv_qt_shell")
  endif()
  set(_nv_ota_guest_cmake "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/framework/guest-wasm/cxx/NvOtaGuest.cmake")
  if(NV_ENABLE_OTA_GUEST AND EXISTS "${_nv_ota_guest_cmake}")
    include("${_nv_ota_guest_cmake}")
    if(TARGET nv_ota_guest_cabi)
      target_compile_definitions(nv_qt_shell PRIVATE NV_HAS_OTA_GUEST=1)
      target_link_libraries(nv_qt_shell PRIVATE nv::ota_guest_cabi)
      get_target_property(_nv_ota_type nv_ota_guest_cabi TYPE)
      if(_nv_ota_type STREQUAL "SHARED_LIBRARY")
        add_custom_command(TARGET nv_qt_shell POST_BUILD
          COMMAND "${CMAKE_COMMAND}" -E copy_if_different
            "$<TARGET_FILE:nv::ota_guest_cabi>"
            "$<TARGET_FILE_DIR:nv_qt_shell>"
          COMMENT "Staging libnativeview_guest_wasm alongside nv_qt_shell")
      endif()
    endif()
  endif()
endif()
nv_link_app_scene_module(nv_qt_shell qt)

enable_testing()

nv_add_app_module_fixtures(nv_qt_fixture)

add_executable(nv_qt_shell_test
  tests/basic.cpp
  tests/lifecycle.cpp
  tests/rendering/input_scroll.cpp
  tests/rendering/press_focus.cpp
  tests/controls/text_input_spans.cpp
  tests/controls/text_input_selection.cpp
  tests/rendering/widget_top_layer.cpp
  tests/rendering/shadow.cpp
  tests/rendering/text_lines.cpp
  tests/rendering/borders.cpp
  tests/rendering/a11y_media.cpp
  tests/rendering/canvas_pair.cpp
  tests/rendering/svg.cpp
  tests/controls/components.cpp
  tests/controls/button.cpp
  tests/controls/toggle_progress.cpp
  tests/controls/checkbox_slider.cpp
  tests/controls/select_date_picker.cpp
  tests/controls/segmented_color_picker.cpp
  tests/controls/time_picker_stepper.cpp
  tests/rendering/leaf_measure_pointer_parity.cpp
  tests/window_manager.cpp
  tests/direct_modules.cpp
  tests/platform/webview_video.cpp
  tests/platform/desktop_menu.cpp
  tests/conformance.cpp
)
nv_set_desktop_warnings(nv_qt_shell_test QT_MSVC)
nv_use_app_module_fixtures(nv_qt_shell_test nv_qt_fixture)
nv_use_direct_os_app_fixture(nv_qt_shell_test nv_qt_fixture)
if(NOT TARGET nv::image_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/image/cxx" "${CMAKE_BINARY_DIR}/nv_image_cxx")
endif()
if(NOT TARGET nv::text_input_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/text-input/cxx" "${CMAKE_BINARY_DIR}/nv_text_input_cxx")
endif()
if(NOT TARGET nv::button_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/button/cxx" "${CMAKE_BINARY_DIR}/nv_button_cxx")
endif()
if(NOT TARGET nv::toggle_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/toggle/cxx" "${CMAKE_BINARY_DIR}/nv_toggle_cxx")
endif()
if(NOT TARGET nv::progress_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/progress/cxx" "${CMAKE_BINARY_DIR}/nv_progress_cxx")
endif()
if(NOT TARGET nv::checkbox_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/checkbox/cxx" "${CMAKE_BINARY_DIR}/nv_checkbox_cxx")
endif()
if(NOT TARGET nv::slider_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/slider/cxx" "${CMAKE_BINARY_DIR}/nv_slider_cxx")
endif()
if(NOT TARGET nv::select_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/select/cxx" "${CMAKE_BINARY_DIR}/nv_select_cxx")
endif()
if(NOT TARGET nv::date_picker_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/date-picker/cxx" "${CMAKE_BINARY_DIR}/nv_date_picker_cxx")
endif()
if(NOT TARGET nv::segmented_control_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/segmented-control/cxx" "${CMAKE_BINARY_DIR}/nv_segmented_control_cxx")
endif()
if(NOT TARGET nv::color_picker_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/color-picker/cxx" "${CMAKE_BINARY_DIR}/nv_color_picker_cxx")
endif()
if(NOT TARGET nv::time_picker_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/time-picker/cxx" "${CMAKE_BINARY_DIR}/nv_time_picker_cxx")
endif()
if(NOT TARGET nv::stepper_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/stepper/cxx" "${CMAKE_BINARY_DIR}/nv_stepper_cxx")
endif()
target_link_libraries(nv_qt_shell_test PRIVATE
  nv::backend_qt
  nv::image_cxx
  nv::text_input_cxx
  nv::button_cxx
  nv::toggle_cxx
  nv::progress_cxx
  nv::checkbox_cxx
  nv::slider_cxx
  nv::select_cxx
  nv::date_picker_cxx
  nv::segmented_control_cxx
  nv::color_picker_cxx
  nv::time_picker_cxx
  nv::stepper_cxx
  nv::canvas_cxx
  nv::svg_cxx
  nv::host_test_support
  nv::svg_cxx_fixture
)
nv_link_qt_os_modules(nv_qt_shell_test)
nv_link_app_scene_module(nv_qt_shell_test qt)
add_test(NAME qt_shell_test COMMAND nv_qt_shell_test)
set_tests_properties(qt_shell_test PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen")

# Own executable: it configures a two-screen (dpr 1 / dpr 2) offscreen QPA before `QApplication`.
add_executable(nv_qt_dpr_reparent_test tests/dpr_reparent.cpp)
nv_set_desktop_warnings(nv_qt_dpr_reparent_test QT_MSVC)
target_link_libraries(nv_qt_dpr_reparent_test PRIVATE
  nv::backend_qt
  nv::host_test_support
)
add_test(NAME qt_dpr_reparent_test COMMAND nv_qt_dpr_reparent_test)

# Minimal consumer compile-check: links ONLY `nv::backend_qt` (zero `nv::{svg,canvas}_cxx`).
add_executable(nv_qt_backend_consumer_check tests/backend_consumer_check.cpp)
nv_set_desktop_warnings(nv_qt_backend_consumer_check QT_MSVC)
target_link_libraries(nv_qt_backend_consumer_check PRIVATE nv::backend_qt)
add_test(NAME qt_backend_consumer_check COMMAND nv_qt_backend_consumer_check)

add_executable(nv_qt_pack_conformance_test tests/pack_conformance.cpp)
nv_set_desktop_warnings(nv_qt_pack_conformance_test QT_MSVC)
target_link_libraries(nv_qt_pack_conformance_test PRIVATE nv::backend_qt nv::host_test_support)
nv_configure_host_modules(TARGET nv_qt_pack_conformance_test HOST qt SCOPE PRIVATE EXPLICIT_MODULES MODULES "canvas;svg;shader;gauge;charts")
add_test(NAME qt_pack_conformance_test COMMAND nv_qt_pack_conformance_test)
set_tests_properties(qt_pack_conformance_test PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen")

add_executable(nv_qt_reconcile_alloc_test tests/reconcile_alloc.cpp)
nv_set_desktop_warnings(nv_qt_reconcile_alloc_test QT_MSVC)
target_link_libraries(nv_qt_reconcile_alloc_test PRIVATE nv::backend_qt nv::host_test_support)
if(TARGET nv::backend_qt_quick)
  target_link_libraries(nv_qt_reconcile_alloc_test PRIVATE nv::backend_qt_quick)
  target_compile_definitions(nv_qt_reconcile_alloc_test PRIVATE NV_QT_HAS_QUICK=1)
endif()
add_test(NAME qt_reconcile_alloc_test COMMAND nv_qt_reconcile_alloc_test)
set_tests_properties(qt_reconcile_alloc_test PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_QUICK_BACKEND=software")

add_executable(nv_qt_screenshot_hot_reload_test tests/screenshot_hot_reload.cpp)
nv_set_desktop_warnings(nv_qt_screenshot_hot_reload_test QT_MSVC)
nv_use_app_module_fixtures(nv_qt_screenshot_hot_reload_test nv_qt_fixture)
target_link_libraries(nv_qt_screenshot_hot_reload_test PRIVATE nv::backend_qt nv::host_test_support)
if(TARGET nv::backend_qt_quick)
  target_link_libraries(nv_qt_screenshot_hot_reload_test PRIVATE nv::backend_qt_quick)
endif()
add_test(NAME qt_screenshot_hot_reload_test COMMAND nv_qt_screenshot_hot_reload_test)
# An answer that never comes ends the test server after 120 s. This limit is for a host that hangs itself.
set_tests_properties(qt_screenshot_hot_reload_test PROPERTIES TIMEOUT 300)
set_tests_properties(qt_screenshot_hot_reload_test PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_QUICK_BACKEND=software")

nv_host_sanitize(nv_backend_qt nv_qt_shell nv_qt_shell_test nv_qt_dpr_reparent_test nv_qt_backend_consumer_check nv_qt_pack_conformance_test nv_qt_reconcile_alloc_test nv_qt_screenshot_hot_reload_test)

# Qt Quick host (`NvQtQuickItem`, QML `import Nv 1.0` / `NvSurface`): optional with the Quick
# component (Homebrew: qtdeclarative).
if(TARGET nv::backend_qt_quick)
  target_link_libraries(nv_qt_shell PRIVATE nv::backend_qt_quick)
  target_link_libraries(nv_qt_backend_consumer_check PRIVATE nv::backend_qt_quick)

  find_package(Qt6 REQUIRED COMPONENTS Test)
  add_executable(nv_qt_quick_test
    tests/quick/core.cpp
    tests/quick/input.cpp
    tests/quick/press_focus.cpp
    tests/quick/text_input_spans.cpp
    tests/quick/top_layer.cpp
    tests/quick/media_canvas.cpp
    tests/quick/svg.cpp
    tests/quick/components.cpp
    tests/quick/button.cpp
    tests/quick/leaf_measure_pointer_parity.cpp
    tests/quick/transform.cpp
  )
  nv_set_desktop_warnings(nv_qt_quick_test QT_MSVC)
  nv_use_app_module_fixtures(nv_qt_quick_test nv_qt_fixture)
  target_link_libraries(nv_qt_quick_test PRIVATE
    Qt6::Test
    nv::backend_qt_quick
    nv::image_cxx
    nv::text_input_cxx
    nv::button_cxx
    nv::toggle_cxx
    nv::progress_cxx
    nv::checkbox_cxx
    nv::slider_cxx
    nv::select_cxx
    nv::date_picker_cxx
    nv::segmented_control_cxx
    nv::color_picker_cxx
    nv::time_picker_cxx
    nv::stepper_cxx
    nv::canvas_cxx
    nv::svg_cxx
    nv::host_test_support
    nv::svg_cxx_fixture
  )
  nv_configure_host_modules(TARGET nv_qt_quick_test HOST qt SCOPE PRIVATE)
  add_test(NAME qt_quick_test COMMAND nv_qt_quick_test)
  set_tests_properties(qt_quick_test PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_QUICK_BACKEND=software")

  add_executable(nv_qt_quick_filters_test tests/quick/filters.cpp)
  nv_set_desktop_warnings(nv_qt_quick_filters_test QT_MSVC)
  target_link_libraries(nv_qt_quick_filters_test PRIVATE nv::backend_qt_quick nv::host_test_support)
  add_test(NAME qt_quick_filters_test COMMAND nv_qt_quick_filters_test)
  set_tests_properties(qt_quick_filters_test PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_QUICK_BACKEND=software")

  nv_host_sanitize(nv_backend_qt_quick nv_qt_quick_test nv_qt_quick_filters_test)
endif()

if(NOT TARGET nv::gpu_canvas_qt)
  add_subdirectory(
    "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/gpu-canvas/qt"
    "${CMAKE_BINARY_DIR}/nv_gpu_canvas_qt"
  )
endif()
add_executable(nv_qt_gpu_surface_test
  "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/gpu-canvas/qt/tests/component.cpp"
)
nv_set_desktop_warnings(nv_qt_gpu_surface_test QT_MSVC)
target_link_libraries(nv_qt_gpu_surface_test PRIVATE nv::gpu_canvas_qt nv::backend_qt nv::host_test_support)
add_test(NAME qt_gpu_surface_test COMMAND nv_qt_gpu_surface_test)
set_tests_properties(qt_gpu_surface_test PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen")
nv_host_sanitize(nv_gpu_canvas_host nv_gpu_canvas_qt nv_qt_gpu_surface_test)

if(NOT TARGET nv::native_component_qt)
  add_subdirectory(
    "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/native-component/qt"
    "${CMAKE_BINARY_DIR}/nv_native_component_qt"
  )
endif()
add_executable(nv_qt_native_component_test
  "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/native-component/qt/tests/behavior.cpp"
)
nv_set_desktop_warnings(nv_qt_native_component_test QT_MSVC)
target_link_libraries(nv_qt_native_component_test PRIVATE nv::native_component_qt nv::backend_qt nv::host_test_support)
if(TARGET nv::backend_qt_quick)
  target_link_libraries(nv_qt_native_component_test PRIVATE nv::backend_qt_quick)
endif()
add_test(NAME qt_native_component_test COMMAND nv_qt_native_component_test)
set_tests_properties(qt_native_component_test PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_QUICK_BACKEND=software")
nv_host_sanitize(nv_native_component_qt nv_qt_native_component_test)

add_executable(nv_qt_filters_test tests/rendering/filters.cpp)
nv_set_desktop_warnings(nv_qt_filters_test QT_MSVC)
target_link_libraries(nv_qt_filters_test PRIVATE nv::backend_qt nv::host_test_support)
add_test(NAME qt_filters_test COMMAND nv_qt_filters_test)
set_tests_properties(qt_filters_test PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen")
nv_host_sanitize(nv_qt_filters_test)
