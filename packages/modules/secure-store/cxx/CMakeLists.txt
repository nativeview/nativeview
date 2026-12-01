cmake_minimum_required(VERSION 3.24)
project(nve_secure_store_cxx LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveCodegen.cmake")
nve_ensure_abi_codegen()

if(NOT TARGET nve_secure_store_cxx)
  add_library(nve_secure_store_cxx INTERFACE)
  add_library(nve::secure_store_cxx ALIAS nve_secure_store_cxx)
  target_include_directories(nve_secure_store_cxx INTERFACE "${CMAKE_CURRENT_SOURCE_DIR}/include")
  target_link_libraries(nve_secure_store_cxx INTERFACE nve::host_cxx)
endif()

if(MSVC)
  set(_nve_mod_warnings /W4 /WX /Zc:__cplusplus /utf-8 /permissive-)
else()
  set(_nve_mod_warnings -Wall -Wextra -Werror)
endif()

if(NOT TARGET nve_secure_store_win)
  add_library(nve_secure_store_win STATIC EXCLUDE_FROM_ALL windows/NveSecureStoreWin.cpp)
  add_library(nve::secure_store_win ALIAS nve_secure_store_win)
  set_target_properties(nve_secure_store_win PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON AUTOMOC OFF)
  target_include_directories(nve_secure_store_win PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}")
  target_compile_options(nve_secure_store_win PRIVATE ${_nve_mod_warnings})
  target_link_libraries(nve_secure_store_win PUBLIC nve::secure_store_cxx)
  if(WIN32)
    target_compile_definitions(nve_secure_store_win PRIVATE NOMINMAX WIN32_LEAN_AND_MEAN UNICODE _UNICODE)
    target_link_libraries(nve_secure_store_win PRIVATE advapi32)
  endif()
endif()

if(TARGET PkgConfig::GTK4 AND NOT TARGET nve_secure_store_gtk)
  add_library(nve_secure_store_gtk STATIC EXCLUDE_FROM_ALL gtk/NveSecureStoreGtk.cpp)
  add_library(nve::secure_store_gtk ALIAS nve_secure_store_gtk)
  set_target_properties(nve_secure_store_gtk PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON AUTOMOC OFF)
  target_include_directories(nve_secure_store_gtk PUBLIC
    "${CMAKE_CURRENT_SOURCE_DIR}"
    "${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/include")
  target_compile_options(nve_secure_store_gtk PRIVATE ${_nve_mod_warnings})
  target_link_libraries(nve_secure_store_gtk PUBLIC nve::secure_store_cxx PkgConfig::GTK4)
endif()

if(TARGET Qt6::Widgets AND NOT TARGET nve_secure_store_qt)
  add_library(nve_secure_store_qt STATIC EXCLUDE_FROM_ALL qt/NveSecureStoreQt.cpp)
  add_library(nve::secure_store_qt ALIAS nve_secure_store_qt)
  set_target_properties(nve_secure_store_qt PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON)
  target_include_directories(nve_secure_store_qt PUBLIC
    "${CMAKE_CURRENT_SOURCE_DIR}"
    "${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/include")
  target_compile_definitions(nve_secure_store_qt PRIVATE QT_NO_KEYWORDS)
  target_compile_options(nve_secure_store_qt PRIVATE ${_nve_mod_warnings})
  target_link_libraries(nve_secure_store_qt PUBLIC nve::secure_store_cxx Qt6::Widgets)
  if(APPLE)
    target_link_libraries(nve_secure_store_qt PRIVATE "-framework Security" "-framework CoreFoundation")
  elseif(WIN32)
    target_link_libraries(nve_secure_store_qt PRIVATE nve::secure_store_win)
  else()
    find_package(PkgConfig QUIET)
    if(PkgConfig_FOUND)
      pkg_check_modules(_NVE_QT_GIO QUIET IMPORTED_TARGET gio-2.0)
      if(TARGET PkgConfig::_NVE_QT_GIO)
        target_sources(nve_secure_store_qt PRIVATE gtk/NveSecureStoreGtk.cpp)
        target_compile_definitions(nve_secure_store_qt PRIVATE NVE_SECURE_STORE_QT_HAS_GIO=1)
        target_link_libraries(nve_secure_store_qt PRIVATE PkgConfig::_NVE_QT_GIO)
      endif()
    endif()
  endif()
endif()

get_property(_nve_enabled_langs GLOBAL PROPERTY ENABLED_LANGUAGES)
if(APPLE AND "OBJCXX" IN_LIST _nve_enabled_langs AND NOT TARGET nve_secure_store_apple)
  add_library(nve_secure_store_apple STATIC EXCLUDE_FROM_ALL apple/NveSecureStoreApple.mm)
  add_library(nve::secure_store_apple ALIAS nve_secure_store_apple)
  set_target_properties(nve_secure_store_apple PROPERTIES OBJCXX_STANDARD 20 OBJCXX_STANDARD_REQUIRED ON AUTOMOC OFF)
  target_include_directories(nve_secure_store_apple PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}/apple")
  target_compile_options(nve_secure_store_apple PRIVATE -fobjc-arc ${_nve_mod_warnings})
  target_link_libraries(nve_secure_store_apple PUBLIC
    nve::secure_store_cxx
    "-framework Foundation"
    "-framework CoreFoundation"
    "-framework Security"
  )
endif()
