cmake_minimum_required(VERSION 3.24)
project(nv_companion_gtk LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")

option(NV_COMPANION_GTK_PORTABLE_ONLY "Build nv_companion_gtk without linking GTK4 widgets" OFF)

if(NOT TARGET nv_companion_gtk)
  add_library(nv_companion_gtk STATIC
    src/bridge.cpp
  )
  add_library(nv::companion_gtk ALIAS nv_companion_gtk)

  set_target_properties(nv_companion_gtk PROPERTIES
    CXX_STANDARD 20
    CXX_STANDARD_REQUIRED ON
  )
  target_include_directories(nv_companion_gtk PUBLIC
    "${CMAKE_CURRENT_SOURCE_DIR}/include"
    "${CMAKE_CURRENT_SOURCE_DIR}/../include"
  )
  nv_set_desktop_warnings(nv_companion_gtk)
  target_link_libraries(nv_companion_gtk PUBLIC
    nv::host_cxx
    nv::runtime
  )

  if(NOT NV_COMPANION_GTK_PORTABLE_ONLY)
    if(TARGET nv::backend_gtk)
      target_compile_definitions(nv_companion_gtk PUBLIC NV_COMPANION_WITH_GTK4=1)
      target_link_libraries(nv_companion_gtk PUBLIC nv::backend_gtk PkgConfig::GTK4)
    else()
      find_package(PkgConfig QUIET)
      if(PkgConfig_FOUND)
        pkg_check_modules(NV_COMPANION_GTK4 QUIET IMPORTED_TARGET gtk4)
        if(TARGET PkgConfig::NV_COMPANION_GTK4)
          target_compile_definitions(nv_companion_gtk PUBLIC NV_COMPANION_WITH_GTK4_ACTIONS=1)
          target_link_libraries(nv_companion_gtk PUBLIC PkgConfig::NV_COMPANION_GTK4)
        endif()
      endif()
    endif()
  endif()
endif()
