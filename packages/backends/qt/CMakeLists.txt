cmake_minimum_required(VERSION 3.24)
project(nve_backend_qt LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveHostStack.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveDesktopToolkits.cmake")
nve_find_qt6()

if(NOT TARGET nve_backend_qt)
  add_library(nve_backend_qt STATIC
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
  nve_set_desktop_warnings(nve_backend_qt QT_MSVC)
  target_link_libraries(nve_backend_qt PUBLIC
    nve::host_cxx
    nve::runtime
    Qt6::Widgets
    Qt6::Svg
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
  nve_set_desktop_warnings(nve_backend_qt_quick QT_MSVC)
  target_link_libraries(nve_backend_qt_quick PUBLIC
    nve::backend_qt
    Qt6::Quick
    Qt6::Qml
  )
  target_compile_definitions(nve_backend_qt_quick PUBLIC NVE_QT_HAS_QUICK=1)
endif()
