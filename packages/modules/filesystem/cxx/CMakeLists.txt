cmake_minimum_required(VERSION 3.24)
project(nve_filesystem_cxx LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveCodegen.cmake")
nve_ensure_abi_codegen()

if(NOT TARGET nve_filesystem_cxx)
  add_library(nve_filesystem_cxx INTERFACE)
  add_library(nve::filesystem_cxx ALIAS nve_filesystem_cxx)
  target_include_directories(nve_filesystem_cxx INTERFACE "${CMAKE_CURRENT_SOURCE_DIR}/include")
  target_link_libraries(nve_filesystem_cxx INTERFACE nve::host_cxx)
endif()

if(MSVC)
  set(_nve_mod_warnings /W4 /WX /Zc:__cplusplus /utf-8 /permissive-)
else()
  set(_nve_mod_warnings -Wall -Wextra -Werror)
endif()

if(NOT TARGET nve_filesystem_win)
  add_library(nve_filesystem_win STATIC EXCLUDE_FROM_ALL windows/NveFilesystemWin.cpp)
  add_library(nve::filesystem_win ALIAS nve_filesystem_win)
  set_target_properties(nve_filesystem_win PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON AUTOMOC OFF)
  target_include_directories(nve_filesystem_win PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}")
  target_compile_options(nve_filesystem_win PRIVATE ${_nve_mod_warnings})
  target_link_libraries(nve_filesystem_win PUBLIC nve::filesystem_cxx)
  if(WIN32)
    target_compile_definitions(nve_filesystem_win PRIVATE NOMINMAX WIN32_LEAN_AND_MEAN UNICODE _UNICODE)
    target_link_libraries(nve_filesystem_win PRIVATE shell32 ole32 uuid user32)
  endif()
endif()

if(TARGET PkgConfig::GTK4 AND NOT TARGET nve_filesystem_gtk)
  add_library(nve_filesystem_gtk STATIC EXCLUDE_FROM_ALL gtk/NveFilesystemGtk.cpp)
  add_library(nve::filesystem_gtk ALIAS nve_filesystem_gtk)
  set_target_properties(nve_filesystem_gtk PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON AUTOMOC OFF)
  target_include_directories(nve_filesystem_gtk PUBLIC
    "${CMAKE_CURRENT_SOURCE_DIR}"
    "${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/include")
  target_compile_options(nve_filesystem_gtk PRIVATE ${_nve_mod_warnings})
  target_link_libraries(nve_filesystem_gtk PUBLIC nve::filesystem_cxx PkgConfig::GTK4)
endif()

if(TARGET Qt6::Widgets AND NOT TARGET nve_filesystem_qt)
  add_library(nve_filesystem_qt STATIC EXCLUDE_FROM_ALL qt/NveFilesystemQt.cpp)
  add_library(nve::filesystem_qt ALIAS nve_filesystem_qt)
  set_target_properties(nve_filesystem_qt PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON)
  target_include_directories(nve_filesystem_qt PUBLIC
    "${CMAKE_CURRENT_SOURCE_DIR}"
    "${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/include")
  target_compile_definitions(nve_filesystem_qt PRIVATE QT_NO_KEYWORDS)
  target_compile_options(nve_filesystem_qt PRIVATE ${_nve_mod_warnings})
  target_link_libraries(nve_filesystem_qt PUBLIC nve::filesystem_cxx Qt6::Widgets)
endif()

get_property(_nve_enabled_langs GLOBAL PROPERTY ENABLED_LANGUAGES)
if(APPLE AND "OBJCXX" IN_LIST _nve_enabled_langs AND NOT TARGET nve_filesystem_apple)
  add_library(nve_filesystem_apple STATIC EXCLUDE_FROM_ALL apple/NveFilesystemApple.mm)
  add_library(nve::filesystem_apple ALIAS nve_filesystem_apple)
  set_target_properties(nve_filesystem_apple PROPERTIES OBJCXX_STANDARD 20 OBJCXX_STANDARD_REQUIRED ON AUTOMOC OFF)
  target_include_directories(nve_filesystem_apple PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}/apple")
  target_compile_options(nve_filesystem_apple PRIVATE -fobjc-arc ${_nve_mod_warnings})
  target_link_libraries(nve_filesystem_apple PUBLIC
    nve::filesystem_cxx
    "-framework Foundation"
    "-framework UniformTypeIdentifiers"
  )
  if(IOS)
    target_link_libraries(nve_filesystem_apple PUBLIC "-framework UIKit")
  else()
    target_link_libraries(nve_filesystem_apple PUBLIC "-framework AppKit")
  endif()
endif()
