cmake_minimum_required(VERSION 3.24)
project(nv_backend_qt LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvHostStack.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvDesktopToolkits.cmake")
nv_find_qt6()

if(NOT TARGET nv_backend_qt)
  add_library(nv_backend_qt STATIC
    NvQtHost.cpp
    NvQtPaint.cpp
    NvQtSemantics.cpp
    NvQtShadow.cpp
    NvQtText.cpp
    NvQtWidget.hpp
    NvQtWidget.cpp
    NvQtCustomWidgets.cpp
    NvQtWidgetReconciler.cpp
    NvQtWidgetTopLayer.cpp
    NvQtWindowManager.hpp
    NvQtWindowManager.cpp
  )
  add_library(nv::backend_qt ALIAS nv_backend_qt)

  set_target_properties(nv_backend_qt PROPERTIES
    CXX_STANDARD 20
    CXX_STANDARD_REQUIRED ON
    AUTOMOC ON
  )
  target_include_directories(nv_backend_qt PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}")
  nv_set_desktop_warnings(nv_backend_qt QT_MSVC)
  target_link_libraries(nv_backend_qt PUBLIC
    nv::host_cxx
    nv::runtime
    Qt6::Widgets
    Qt6::Svg
  )
endif()

# Qt Quick backend (`NvQtQuickItem`, QML `import Nv 1.0` / `NvSurface`): optional with Quick/Qml.
if(TARGET Qt6::Quick AND TARGET Qt6::Qml AND NOT TARGET nv_backend_qt_quick)
  add_library(nv_backend_qt_quick STATIC
    NvQtQuickItem.hpp
    NvQtQuickItem.cpp
    NvQtQuickInput.cpp
    NvQtQuickAccessible.cpp
    NvQtQuickTopLayer.cpp
    NvQtSGBuilder.cpp
    NvQtQuickRaster.cpp
  )
  add_library(nv::backend_qt_quick ALIAS nv_backend_qt_quick)

  set_target_properties(nv_backend_qt_quick PROPERTIES
    CXX_STANDARD 20
    CXX_STANDARD_REQUIRED ON
    AUTOMOC ON
  )
  target_include_directories(nv_backend_qt_quick PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}")
  nv_set_desktop_warnings(nv_backend_qt_quick QT_MSVC)
  target_link_libraries(nv_backend_qt_quick PUBLIC
    nv::backend_qt
    Qt6::Quick
    Qt6::Qml
  )
  target_compile_definitions(nv_backend_qt_quick PUBLIC NV_QT_HAS_QUICK=1)
endif()
