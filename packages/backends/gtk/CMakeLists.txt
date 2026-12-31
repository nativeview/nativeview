cmake_minimum_required(VERSION 3.24)
project(nv_backend_gtk LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvHostStack.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvDesktopToolkits.cmake")

if(NOT TARGET nv_backend_gtk)
  nv_find_gtk4()

  add_library(nv_backend_gtk STATIC
    Host.cpp
    Input.cpp
    A11y.cpp
    Style.cpp
    Borders.cpp
    ShapeShadows.cpp
    ClipFade.cpp
    FilterCpu.cpp
    BlendMask.cpp
    Reconciler.cpp
    StackingPromotion.cpp
    Bindings.cpp
    DropTarget.cpp
    TopLayer.cpp
    Text.cpp
    WindowManager.cpp
    OffscreenCapture.cpp
  )
  add_library(nv::backend_gtk ALIAS nv_backend_gtk)

  set_target_properties(nv_backend_gtk PROPERTIES
    CXX_STANDARD 20
    CXX_STANDARD_REQUIRED ON
  )
  target_include_directories(nv_backend_gtk PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}/include")
  nv_set_desktop_warnings(nv_backend_gtk)
  target_link_libraries(nv_backend_gtk PUBLIC
    nv::host_cxx
    nv::runtime
    PkgConfig::GTK4
  )
endif()
