cmake_minimum_required(VERSION 3.24)
project(nve_backend_gtk LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveHostStack.cmake")

if(NOT TARGET nve_backend_gtk)
  find_package(PkgConfig REQUIRED)
  pkg_check_modules(GTK4 REQUIRED IMPORTED_TARGET gtk4)

  add_library(nve_backend_gtk STATIC
    NveGtkHost.cpp
    NveGtkInput.cpp
    NveGtkMedia.cpp
    NveGtkSvg.cpp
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
  target_compile_options(nve_backend_gtk PRIVATE -Wall -Wextra -Werror)
  target_link_libraries(nve_backend_gtk PUBLIC
    nve::host_cxx
    nve::runtime
    PkgConfig::GTK4
  )
  # Transitional M3b PRIVATE links until M4-4 evicts svg/canvas into component plugins.
  target_link_libraries(nve_backend_gtk PRIVATE
    nve::canvas_cxx
    nve::svg_cxx
  )
endif()
