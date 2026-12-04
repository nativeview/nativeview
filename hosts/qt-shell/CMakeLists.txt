cmake_minimum_required(VERSION 3.24)
project(nve_qt_shell LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_AUTOMOC ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

# Default desktop shell modules (override with -DNVE_MODULES="" for zero-plugin builds).
set(NVE_MODULES "image;text-input;svg;canvas;toggle;gauge;progress;date-text;charts" CACHE STRING "Semicolon-separated NVE modules linked into nve-qt-shell")

include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NveDesktopToolkits.cmake")
nve_enable_apple_objc_if_needed()
nve_find_qt6()

include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NveHostStack.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NveOsModules.cmake")

add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../packages/backends/qt"
  "${CMAKE_BINARY_DIR}/nve_backend_qt"
)

add_executable(nve_qt_shell main.cpp)
target_include_directories(nve_qt_shell PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
nve_set_desktop_warnings(nve_qt_shell QT_MSVC)
target_link_libraries(nve_qt_shell PRIVATE nve::backend_qt)
nve_link_qt_os_modules(nve_qt_shell)
nve_link_app_scene_module(nve_qt_shell qt)

enable_testing()

nve_add_app_module_fixtures(nve_qt_fixture)

add_executable(nve_qt_shell_test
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
target_include_directories(nve_qt_shell_test PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
nve_set_desktop_warnings(nve_qt_shell_test QT_MSVC)
nve_use_app_module_fixtures(nve_qt_shell_test nve_qt_fixture)
nve_use_direct_os_app_fixture(nve_qt_shell_test nve_qt_fixture)
if(NOT TARGET nve::image_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/image/cxx" "${CMAKE_BINARY_DIR}/nve_image_cxx")
endif()
if(NOT TARGET nve::text_input_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../packages/modules/text-input/cxx" "${CMAKE_BINARY_DIR}/nve_text_input_cxx")
endif()
target_link_libraries(nve_qt_shell_test PRIVATE
  nve::backend_qt
  nve::image_cxx
  nve::text_input_cxx
  nve::canvas_cxx
  nve::svg_cxx
  nve::host_test_support
  nve::svg_cxx_fixture
)
nve_link_qt_os_modules(nve_qt_shell_test)
nve_link_app_scene_module(nve_qt_shell_test qt)
add_test(NAME qt_shell_test COMMAND nve_qt_shell_test)
set_tests_properties(qt_shell_test PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen")

# Own executable: it configures a two-screen (dpr 1 / dpr 2) offscreen QPA before `QApplication`.
add_executable(nve_qt_dpr_reparent_test tests/qt_dpr_reparent_test.cpp)
target_include_directories(nve_qt_dpr_reparent_test PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
nve_set_desktop_warnings(nve_qt_dpr_reparent_test QT_MSVC)
target_link_libraries(nve_qt_dpr_reparent_test PRIVATE
  nve::backend_qt
  nve::host_test_support
)
add_test(NAME qt_dpr_reparent_test COMMAND nve_qt_dpr_reparent_test)

# Minimal consumer compile-check: links ONLY `nve::backend_qt` (zero `nve::{svg,canvas}_cxx`).
add_executable(nve_qt_backend_consumer_check tests/qt_backend_consumer_check.cpp)
nve_set_desktop_warnings(nve_qt_backend_consumer_check QT_MSVC)
target_link_libraries(nve_qt_backend_consumer_check PRIVATE nve::backend_qt)
add_test(NAME qt_backend_consumer_check COMMAND nve_qt_backend_consumer_check)

nve_host_sanitize(nve_backend_qt nve_qt_shell nve_qt_shell_test nve_qt_dpr_reparent_test nve_qt_backend_consumer_check)

# Qt Quick host (`NveQtQuickItem`, QML `import Nve 1.0` / `NveSurface`): optional with the Quick
# component (Homebrew: qtdeclarative).
if(TARGET nve::backend_qt_quick)
  target_link_libraries(nve_qt_shell PRIVATE nve::backend_qt_quick)
  target_link_libraries(nve_qt_backend_consumer_check PRIVATE nve::backend_qt_quick)

  add_executable(nve_qt_quick_test
    tests/qt_quick_test.cpp
    tests/qt_quick_input_test.cpp
    tests/qt_quick_top_layer_test.cpp
    tests/qt_quick_media_canvas_test.cpp
    tests/qt_quick_svg_test.cpp
    tests/qt_quick_components_test.cpp
  )
  target_include_directories(nve_qt_quick_test PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  nve_set_desktop_warnings(nve_qt_quick_test QT_MSVC)
  nve_use_app_module_fixtures(nve_qt_quick_test nve_qt_fixture)
  target_link_libraries(nve_qt_quick_test PRIVATE
    nve::backend_qt_quick
    nve::image_cxx
    nve::text_input_cxx
    nve::canvas_cxx
    nve::svg_cxx
    nve::host_test_support
    nve::svg_cxx_fixture
  )
  nve_configure_host_modules(TARGET nve_qt_quick_test HOST qt SCOPE PRIVATE)
  add_test(NAME qt_quick_test COMMAND nve_qt_quick_test)
  set_tests_properties(qt_quick_test PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_QUICK_BACKEND=software")

  nve_host_sanitize(nve_backend_qt_quick nve_qt_quick_test)
endif()
