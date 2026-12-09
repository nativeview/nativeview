cmake_minimum_required(VERSION 3.24)
project(nv_backend_apple LANGUAGES C CXX OBJC OBJCXX)

if(NOT TARGET nv::runtime)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvHostStack.cmake")
endif()

if(NOT TARGET nv_backend_apple)
  set(_nv_apple_core_dir "${CMAKE_CURRENT_SOURCE_DIR}/Sources/NativeViewAppleCore")

  set(_nv_apple_sources
    "${_nv_apple_core_dir}/text.m"
    "${CMAKE_CURRENT_SOURCE_DIR}/ValueBridge.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/Support.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/MaskSupport.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/TextLayout.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/KeyboardObserver.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/PaintHostView.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/SceneNodes.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/SceneReconciler.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/TopLayer.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/ComponentHost.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/ComponentHost+MemoryPressure.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/ComponentHost+Session.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/ComponentHost+TopLayer.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/ComponentViewBase.mm"
  )

  if(IOS)
    list(APPEND _nv_apple_sources
      "${CMAKE_CURRENT_SOURCE_DIR}/UiKitSurfaceView.mm"
    )
  else()
    list(APPEND _nv_apple_sources
      "${CMAKE_CURRENT_SOURCE_DIR}/MacLabelField.mm"
      "${CMAKE_CURRENT_SOURCE_DIR}/AppKitSurfaceView.mm"
      "${CMAKE_CURRENT_SOURCE_DIR}/AppKitSurfaceView+DragDrop.mm"
      "${CMAKE_CURRENT_SOURCE_DIR}/OffscreenCapture.mm"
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
    "${CMAKE_CURRENT_SOURCE_DIR}/include"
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
    target_link_libraries(nv_backend_apple PUBLIC
      "-framework Cocoa"
      "-framework ImageIO"
      "-framework IOSurface"
    )
  endif()

  # Keep Objective-C categories (e.g. `NvAppleComponentHost (Session)`, `NvAppKitSurfaceView (DragDrop)`).
  target_link_options(nv_backend_apple INTERFACE -ObjC)
endif()
