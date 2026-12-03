cmake_minimum_required(VERSION 3.24)
project(nve_backend_qt LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveHostStack.cmake")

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

if(MSVC)
  set(_nve_qt_backend_warnings /Zc:__cplusplus /utf-8 /W4 /WX /DNOMINMAX /DWIN32_LEAN_AND_MEAN)
else()
  set(_nve_qt_backend_warnings -Wall -Wextra -Werror)
endif()

if(NOT TARGET nve_backend_qt)
  add_library(nve_backend_qt STATIC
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
  add_library(nve::backend_qt ALIAS nve_backend_qt)

  set_target_properties(nve_backend_qt PROPERTIES
    CXX_STANDARD 20
    CXX_STANDARD_REQUIRED ON
    AUTOMOC ON
  )
  target_include_directories(nve_backend_qt PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}")
  target_compile_options(nve_backend_qt PRIVATE ${_nve_qt_backend_warnings})
  target_link_libraries(nve_backend_qt PUBLIC
    nve::host_cxx
    nve::runtime
    Qt6::Widgets
    Qt6::Svg
  )
  # Transitional M3b PRIVATE links until M4-4 evicts svg/canvas into component plugins.
  target_link_libraries(nve_backend_qt PRIVATE
    nve::canvas_cxx
    nve::svg_cxx
  )
endif()

# Qt Quick backend (`NveQtQuickItem`, QML `import Nve 1.0` / `NveSurface`): optional with Quick/Qml.
if(TARGET Qt6::Quick AND TARGET Qt6::Qml AND NOT TARGET nve_backend_qt_quick)
  add_library(nve_backend_qt_quick STATIC
    NveQtQuickItem.hpp
    NveQtQuickItem.cpp
    NveQtQuickInput.cpp
    NveQtQuickAccessible.cpp
    NveQtQuickTopLayer.cpp
    NveQtSGBuilder.cpp
    NveQtQuickRaster.cpp
  )
  add_library(nve::backend_qt_quick ALIAS nve_backend_qt_quick)

  set_target_properties(nve_backend_qt_quick PROPERTIES
    CXX_STANDARD 20
    CXX_STANDARD_REQUIRED ON
    AUTOMOC ON
  )
  target_include_directories(nve_backend_qt_quick PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}")
  target_compile_options(nve_backend_qt_quick PRIVATE ${_nve_qt_backend_warnings})
  target_link_libraries(nve_backend_qt_quick PUBLIC
    nve::backend_qt
    Qt6::Quick
    Qt6::Qml
  )
  # Transitional M3b PRIVATE links until M4-4 evicts svg/canvas into component plugins.
  target_link_libraries(nve_backend_qt_quick PRIVATE
    nve::canvas_cxx
    nve::svg_cxx
  )
  target_compile_definitions(nve_backend_qt_quick PUBLIC NVE_QT_HAS_QUICK=1)
endif()
