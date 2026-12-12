cmake_minimum_required(VERSION 3.24)
project(nv_companion_windows LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")

option(NV_COMPANION_WINDOWS_PORTABLE_ONLY "Build nv_companion_windows without linking Win32 shell targets" OFF)

if(NOT TARGET nv_linking_win)
  add_subdirectory(
    "${CMAKE_CURRENT_SOURCE_DIR}/../../../modules/linking"
    "${CMAKE_BINARY_DIR}/nv_linking_for_companion"
  )
endif()

if(NOT TARGET nv_companion_windows)
  add_library(nv_companion_windows STATIC
    src/bridge.cpp
  )
  add_library(nv::companion_windows ALIAS nv_companion_windows)

  set_target_properties(nv_companion_windows PROPERTIES
    CXX_STANDARD 20
    CXX_STANDARD_REQUIRED ON
  )
  target_include_directories(nv_companion_windows PUBLIC
    "${CMAKE_CURRENT_SOURCE_DIR}/include"
    "${CMAKE_CURRENT_SOURCE_DIR}/../include"
  )
  nv_set_desktop_warnings(nv_companion_windows)
  target_link_libraries(nv_companion_windows PUBLIC
    nv::host_cxx
    nv::runtime
    nv::linking_win
  )

  if(WIN32 AND NOT NV_COMPANION_WINDOWS_PORTABLE_ONLY AND
     TARGET nv::backend_windows AND TARGET nv::desktop_menu_win)
    target_compile_definitions(nv_companion_windows PUBLIC NV_COMPANION_WITH_WIN32=1)
    target_link_libraries(nv_companion_windows PUBLIC
      nv::backend_windows
      nv::desktop_menu_win
      user32
    )
  endif()
endif()
