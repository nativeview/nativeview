cmake_minimum_required(VERSION 3.24)
project(nve_qt_shell LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
if(APPLE)
  if(NOT DEFINED CMAKE_OBJC_COMPILER AND CMAKE_C_COMPILER)
    set(CMAKE_OBJC_COMPILER "${CMAKE_C_COMPILER}")
  endif()
  if(NOT DEFINED CMAKE_OBJCXX_COMPILER AND CMAKE_CXX_COMPILER)
    set(CMAKE_OBJCXX_COMPILER "${CMAKE_CXX_COMPILER}")
  endif()
  enable_language(OBJC)
  enable_language(OBJCXX)
  set(CMAKE_OBJC_STANDARD 11)
  set(CMAKE_OBJC_STANDARD_REQUIRED ON)
  set(CMAKE_OBJCXX_STANDARD 20)
  set(CMAKE_OBJCXX_STANDARD_REQUIRED ON)
endif()
set(CMAKE_AUTOMOC ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

# Unified prefixes first, then the split Homebrew kegs (qtbase + qtdeclarative). Qt6 resolves
# components next to Qt6Config.cmake only, so split kegs also go on its additional-prefix list.
foreach(_nve_qt_hint IN ITEMS
    "/opt/homebrew/opt/qt" "/opt/homebrew/opt/qtbase" "/opt/homebrew/opt/qtdeclarative" "/opt/homebrew/opt/qtsvg"
    "/usr/local/opt/qt" "/usr/local/opt/qtbase" "/usr/local/opt/qtdeclarative" "/usr/local/opt/qtsvg")
  if(EXISTS "${_nve_qt_hint}")
    list(APPEND CMAKE_PREFIX_PATH "${_nve_qt_hint}")
    list(APPEND QT_ADDITIONAL_PACKAGES_PREFIX_PATH "${_nve_qt_hint}")
  endif()
endforeach()
# 6.8: Qt SVG `feGaussianBlur` with the SVG spec's alternating box windows (6.7.0 shifts even
# windows by 1.5 px) blurs box shadows (`NveQtShadow.cpp`).
find_package(Qt6 6.8 REQUIRED COMPONENTS Widgets Svg OPTIONAL_COMPONENTS Quick Qml)

# `nve::host_cxx` + `nve::runtime` (libnve_runtime) + `nve::canvas_cxx` + app-module fixtures.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NveHostStack.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/cmake/NveOsModules.cmake")

if(MSVC)
  set(_nve_qt_warnings /Zc:__cplusplus /utf-8 /W4 /WX /DNOMINMAX /DWIN32_LEAN_AND_MEAN)
else()
  set(_nve_qt_warnings -Wall -Wextra -Werror)
endif()

add_library(nve_qt_shell_lib STATIC
  NveQtDrawList.cpp
  NveQtSvg.cpp
  NveQtHost.cpp
  NveQtImageCache.cpp
  NveQtPaint.cpp
  NveQtSemantics.cpp
  NveQtShadow.cpp
  NveQtText.cpp
  NveQtWidget.hpp
  NveQtWidget.cpp
  NveQtCustomWidgets.cpp
  NveQtWidgetReconciler.cpp
  NveQtWidgetTopLayer.cpp
  NveQtWindowManager.hpp
  NveQtWindowManager.cpp
)
target_include_directories(nve_qt_shell_lib PUBLIC ${CMAKE_CURRENT_SOURCE_DIR})
target_compile_options(nve_qt_shell_lib PRIVATE ${_nve_qt_warnings})
target_link_libraries(nve_qt_shell_lib PUBLIC nve::host_cxx nve::runtime nve::canvas_cxx nve::svg_cxx Qt6::Widgets Qt6::Svg)
if(APPLE)
  target_sources(nve_qt_shell_lib PRIVATE NveQtAppleWindow.mm)
  set_source_files_properties(NveQtAppleWindow.mm PROPERTIES COMPILE_FLAGS "-fobjc-arc")
  target_link_libraries(nve_qt_shell_lib PRIVATE "-framework AppKit")
endif()
nve_link_qt_os_modules(nve_qt_shell_lib)
nve_link_app_scene_module(nve_qt_shell_lib qt)

add_executable(nve_qt_shell main.cpp)
target_compile_options(nve_qt_shell PRIVATE ${_nve_qt_warnings})
target_link_libraries(nve_qt_shell PRIVATE nve_qt_shell_lib)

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
  tests/qt_window_manager_test.cpp
  tests/qt_direct_modules_test.cpp
  tests/qt_desktop_menu_test.cpp
)
target_compile_options(nve_qt_shell_test PRIVATE ${_nve_qt_warnings})
nve_use_app_module_fixtures(nve_qt_shell_test nve_qt_fixture)
nve_use_direct_os_app_fixture(nve_qt_shell_test nve_qt_fixture)
target_link_libraries(nve_qt_shell_test PRIVATE nve_qt_shell_lib nve::host_test_support nve::svg_cxx_fixture)
add_test(NAME qt_shell_test COMMAND nve_qt_shell_test)
set_tests_properties(qt_shell_test PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen")

# Own executable: it configures a two-screen (dpr 1 / dpr 2) offscreen QPA before `QApplication`.
add_executable(nve_qt_dpr_reparent_test tests/qt_dpr_reparent_test.cpp)
target_compile_options(nve_qt_dpr_reparent_test PRIVATE ${_nve_qt_warnings})
target_link_libraries(nve_qt_dpr_reparent_test PRIVATE nve_qt_shell_lib nve::host_test_support)
add_test(NAME qt_dpr_reparent_test COMMAND nve_qt_dpr_reparent_test)

nve_host_sanitize(nve_qt_shell_lib nve_qt_shell nve_qt_shell_test nve_qt_dpr_reparent_test)

# Qt Quick host (`NveQtQuickItem`, QML `import Nve 1.0` / `NveSurface`): optional with the Quick
# component (Homebrew: qtdeclarative).
if(TARGET Qt6::Quick AND TARGET Qt6::Qml)
  add_library(nve_qt_quick_lib STATIC
    NveQtQuickItem.hpp
    NveQtQuickItem.cpp
    NveQtQuickInput.cpp
    NveQtQuickAccessible.cpp
    NveQtQuickTopLayer.cpp
    NveQtSGBuilder.cpp
    NveQtQuickRaster.cpp
  )
  target_compile_options(nve_qt_quick_lib PRIVATE ${_nve_qt_warnings})
  target_link_libraries(nve_qt_quick_lib PUBLIC nve_qt_shell_lib Qt6::Quick Qt6::Qml)
  target_compile_definitions(nve_qt_quick_lib PUBLIC NVE_QT_HAS_QUICK=1)
  target_link_libraries(nve_qt_shell PRIVATE nve_qt_quick_lib)

  add_executable(nve_qt_quick_test
    tests/qt_quick_test.cpp
    tests/qt_quick_input_test.cpp
    tests/qt_quick_top_layer_test.cpp
    tests/qt_quick_media_canvas_test.cpp
    tests/qt_quick_svg_test.cpp
  )
  target_compile_options(nve_qt_quick_test PRIVATE ${_nve_qt_warnings})
  nve_use_app_module_fixtures(nve_qt_quick_test nve_qt_fixture)
  target_link_libraries(nve_qt_quick_test PRIVATE nve_qt_quick_lib nve::host_test_support nve::svg_cxx_fixture)
  add_test(NAME qt_quick_test COMMAND nve_qt_quick_test)
  set_tests_properties(qt_quick_test PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_QUICK_BACKEND=software")

  nve_host_sanitize(nve_qt_quick_lib nve_qt_quick_test)
endif()
