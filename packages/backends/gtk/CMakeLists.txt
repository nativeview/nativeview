cmake_minimum_required(VERSION 3.24)
project(nve_backend_gtk LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveHostStack.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveDesktopToolkits.cmake")

if(NOT TARGET nve_backend_gtk)
  nve_find_gtk4()

  add_library(nve_backend_gtk STATIC
    NveGtkHost.cpp
    NveGtkInput.cpp
    NveGtkMedia.cpp
    NveGtkStyleA11y.cpp
    NveGtkReconciler.cpp
    NveGtkBindings.cpp
    NveGtkDropTarget.cpp
    NveGtkTopLayer.cpp
    NveGtkText.cpp
    NveGtkWindowManager.cpp
  )
  add_library(nve::backend_gtk ALIAS nve_backend_gtk)

  set_target_properties(nve_backend_gtk PROPERTIES
    CXX_STANDARD 20
    CXX_STANDARD_REQUIRED ON
  )
  target_include_directories(nve_backend_gtk PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}")
  nve_set_desktop_warnings(nve_backend_gtk)
  target_link_libraries(nve_backend_gtk PUBLIC
    nve::host_cxx
    nve::runtime
    PkgConfig::GTK4
  )
endif()
