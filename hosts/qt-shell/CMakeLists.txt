cmake_minimum_required(VERSION 3.24)
project(nv_qt_shell LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_AUTOMOC ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

# Default desktop shell modules (override with -DNV_MODULES="" for zero-plugin builds).
set(NV_MODULES "image;text-input;svg;canvas;toggle;gauge;progress;date-text;charts" CACHE STRING "Semicolon-separated NV modules linked into nv-qt-shell")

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
target_include_directories(nv_qt_shell PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
nv_set_desktop_warnings(nv_qt_shell QT_MSVC)
target_link_libraries(nv_qt_shell PRIVATE nv::backend_qt)
nv_link_qt_os_modules(nv_qt_shell)
nv_link_app_scene_module(nv_qt_shell qt)

enable_testing()

nv_add_app_module_fixtures(nv_qt_fixture)

add_executable(nv_qt_shell_test
  tests/qt_shell_test.cpp
  tests/qt_shell_input_scroll_test.cpp
  tests/qt_widget_top_layer_test.cpp
  tests/qt_shadow_test.cpp
  tests/qt_shell_a11y_media_test.cpp
  tests/qt_shell_canvas_pair_test.cpp
  tests/qt_shell_svg_test.cpp
  tests/qt_shell_components_test.cpp
  tests/qt_window_manager_test.cpp
  tests/qt_direct_modules_test.cpp
  tests/qt_desktop_menu_test.cpp
)
target_include_directories(nv_qt_shell_test PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
nv_set_desktop_warnings(nv_qt_shell_test QT_MSVC)
nv_use_app_module_fixtures(nv_qt_shell_test nv_qt_fixture)
nv_use_direct_os_app_fixture(nv_qt_shell_test nv_qt_fixture)
if(NOT TARGET nv::image_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/image/cxx" "${CMAKE_BINARY_DIR}/nv_image_cxx")
endif()
if(NOT TARGET nv::text_input_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/text-input/cxx" "${CMAKE_BINARY_DIR}/nv_text_input_cxx")
endif()
target_link_libraries(nv_qt_shell_test PRIVATE
  nv::backend_qt
  nv::image_cxx
  nv::text_input_cxx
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
add_executable(nv_qt_dpr_reparent_test tests/qt_dpr_reparent_test.cpp)
target_include_directories(nv_qt_dpr_reparent_test PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
nv_set_desktop_warnings(nv_qt_dpr_reparent_test QT_MSVC)
target_link_libraries(nv_qt_dpr_reparent_test PRIVATE
  nv::backend_qt
  nv::host_test_support
)
add_test(NAME qt_dpr_reparent_test COMMAND nv_qt_dpr_reparent_test)

# Minimal consumer compile-check: links ONLY `nv::backend_qt` (zero `nv::{svg,canvas}_cxx`).
add_executable(nv_qt_backend_consumer_check tests/qt_backend_consumer_check.cpp)
nv_set_desktop_warnings(nv_qt_backend_consumer_check QT_MSVC)
target_link_libraries(nv_qt_backend_consumer_check PRIVATE nv::backend_qt)
add_test(NAME qt_backend_consumer_check COMMAND nv_qt_backend_consumer_check)

nv_host_sanitize(nv_backend_qt nv_qt_shell nv_qt_shell_test nv_qt_dpr_reparent_test nv_qt_backend_consumer_check)

# Qt Quick host (`NvQtQuickItem`, QML `import Nv 1.0` / `NvSurface`): optional with the Quick
# component (Homebrew: qtdeclarative).
if(TARGET nv::backend_qt_quick)
  target_link_libraries(nv_qt_shell PRIVATE nv::backend_qt_quick)
  target_link_libraries(nv_qt_backend_consumer_check PRIVATE nv::backend_qt_quick)

  add_executable(nv_qt_quick_test
    tests/qt_quick_test.cpp
    tests/qt_quick_input_test.cpp
    tests/qt_quick_top_layer_test.cpp
    tests/qt_quick_media_canvas_test.cpp
    tests/qt_quick_svg_test.cpp
    tests/qt_quick_components_test.cpp
  )
  target_include_directories(nv_qt_quick_test PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  nv_set_desktop_warnings(nv_qt_quick_test QT_MSVC)
  nv_use_app_module_fixtures(nv_qt_quick_test nv_qt_fixture)
  target_link_libraries(nv_qt_quick_test PRIVATE
    nv::backend_qt_quick
    nv::image_cxx
    nv::text_input_cxx
    nv::canvas_cxx
    nv::svg_cxx
    nv::host_test_support
    nv::svg_cxx_fixture
  )
  nv_configure_host_modules(TARGET nv_qt_quick_test HOST qt SCOPE PRIVATE)
  add_test(NAME qt_quick_test COMMAND nv_qt_quick_test)
  set_tests_properties(qt_quick_test PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_QUICK_BACKEND=software")

  nv_host_sanitize(nv_backend_qt_quick nv_qt_quick_test)
endif()
