cmake_minimum_required(VERSION 3.24)
project(nv_companion_apple LANGUAGES C CXX OBJC OBJCXX)

if(NOT TARGET nv_companion_apple)
  set(_nv_companion_apple_sources
    "${CMAKE_CURRENT_SOURCE_DIR}/src/bridge.mm"
  )
  if(IOS OR TVOS OR VISIONOS)
    list(APPEND _nv_companion_apple_sources
      "${CMAKE_CURRENT_SOURCE_DIR}/src/ios_dev_sheet.mm"
    )
  else()
    list(APPEND _nv_companion_apple_sources
      "${CMAKE_CURRENT_SOURCE_DIR}/src/macos_dev_sheet.mm"
    )
  endif()

  add_library(nv_companion_apple STATIC ${_nv_companion_apple_sources})
  add_library(nv::companion_apple ALIAS nv_companion_apple)

  set_target_properties(nv_companion_apple PROPERTIES
    C_STANDARD 11 C_STANDARD_REQUIRED ON
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON
    OBJC_STANDARD 11 OBJC_STANDARD_REQUIRED ON
    OBJCXX_STANDARD 20 OBJCXX_STANDARD_REQUIRED ON
  )

  target_include_directories(nv_companion_apple PUBLIC
    "${CMAKE_CURRENT_SOURCE_DIR}/include"
    "${CMAKE_CURRENT_SOURCE_DIR}/../include"
  )
  target_compile_options(nv_companion_apple PRIVATE -fobjc-arc -Wall -Wextra -Werror)

  target_link_libraries(nv_companion_apple PUBLIC
    nv::backend_apple
    nv::runtime
    "-framework JavaScriptCore"
  )
  target_link_options(nv_companion_apple INTERFACE -ObjC)
endif()
