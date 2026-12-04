cmake_minimum_required(VERSION 3.24)
project(nv_backend_apple LANGUAGES C CXX OBJC OBJCXX)

if(NOT TARGET nv::runtime)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvHostStack.cmake")
endif()

if(NOT TARGET nv_backend_apple)
  set(_nv_apple_core_dir "${CMAKE_CURRENT_SOURCE_DIR}/Sources/NativeViewAppleCore")

  set(_nv_apple_sources
    "${_nv_apple_core_dir}/nv_apple_text_core.m"
    "${CMAKE_CURRENT_SOURCE_DIR}/NvAppleValueBridge.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NvAppleSupport.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NvAppleTextLayout.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NvAppleKeyboardObserver.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NvApplePaintHostView.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NvAppleSceneNodes.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NvAppleSceneReconciler.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NvAppleTopLayer.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NvAppleComponentHost.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NvAppleComponentHost+MemoryPressure.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NvAppleComponentHost+Session.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NvAppleComponentHost+TopLayer.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NvAppleComponentViewBase.mm"
  )

  if(IOS)
    list(APPEND _nv_apple_sources
      "${CMAKE_CURRENT_SOURCE_DIR}/NvUiKitSurfaceView.mm"
    )
  else()
    list(APPEND _nv_apple_sources
      "${CMAKE_CURRENT_SOURCE_DIR}/NvMacLabelField.mm"
      "${CMAKE_CURRENT_SOURCE_DIR}/NvAppKitSurfaceView.mm"
      "${CMAKE_CURRENT_SOURCE_DIR}/NvAppKitSurfaceView+DragDrop.mm"
    )
  endif()

  add_library(nv_backend_apple STATIC ${_nv_apple_sources})
  add_library(nv::backend_apple ALIAS nv_backend_apple)

  set_target_properties(nv_backend_apple PROPERTIES
    C_STANDARD 11 C_STANDARD_REQUIRED ON
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON
    OBJC_STANDARD 11 OBJC_STANDARD_REQUIRED ON
    OBJCXX_STANDARD 20 OBJCXX_STANDARD_REQUIRED ON
  )

  target_include_directories(nv_backend_apple PUBLIC
    "${CMAKE_CURRENT_SOURCE_DIR}"
    "${_nv_apple_core_dir}/include"
  )
  target_compile_options(nv_backend_apple PRIVATE -fobjc-arc -Wall -Wextra -Werror)

  target_link_libraries(nv_backend_apple PUBLIC
    nv::host_cxx
    nv::runtime
    "-framework Foundation"
    "-framework QuartzCore"
    "-framework CoreGraphics"
    "-framework CoreText"
  )
  if(IOS)
    target_link_libraries(nv_backend_apple PUBLIC "-framework UIKit")
  else()
    target_link_libraries(nv_backend_apple PUBLIC "-framework Cocoa")
  endif()

  # Keep Objective-C categories (e.g. `NvAppleComponentHost (Session)`, `NvAppKitSurfaceView (DragDrop)`).
  target_link_options(nv_backend_apple INTERFACE -ObjC)
endif()
