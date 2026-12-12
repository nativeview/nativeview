cmake_minimum_required(VERSION 3.24)
project(nv_companion_windows LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")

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
  )

  if(WIN32)
    target_compile_definitions(nv_companion_windows PUBLIC NV_COMPANION_WINDOWS_NATIVE=1)
    if(TARGET nv::backend_windows)
      target_link_libraries(nv_companion_windows PUBLIC nv::backend_windows)
    endif()
    if(TARGET nv::linking_win)
      target_link_libraries(nv_companion_windows PUBLIC nv::linking_win)
    endif()
    if(TARGET nv::desktop_menu_win)
      target_link_libraries(nv_companion_windows PUBLIC nv::desktop_menu_win)
    endif()
    target_link_libraries(nv_companion_windows PUBLIC user32)
  endif()
endif()
