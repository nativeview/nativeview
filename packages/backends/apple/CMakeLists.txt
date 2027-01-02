cmake_minimum_required(VERSION 3.24)
project(nv_backend_apple LANGUAGES C CXX OBJC OBJCXX)

if(NOT TARGET nv::runtime)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvHostStack.cmake")
endif()

if(NOT TARGET nv_backend_apple)
  set(_nv_apple_core_dir "${CMAKE_CURRENT_SOURCE_DIR}/Sources/NativeViewAppleCore")

  set(_nv_apple_sources
    "${_nv_apple_core_dir}/text.m"
    "${_nv_apple_core_dir}/text_decoration.m"
    "${_nv_apple_core_dir}/sheet_anim.m"
    "${_nv_apple_core_dir}/private_spi.m"
    "${CMAKE_CURRENT_SOURCE_DIR}/scene/ValueBridge.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/scene/Support.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/scene/Filters.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/scene/Accessibility.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/scene/Animation.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/scene/MaskSupport.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/scene/ShapeSupport.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/scene/BordersSupport.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/scene/OutlineSupport.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/scene/TextFastPath.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/scene/TextFastPathViews.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/scene/TextLayout.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/scene/TextLayoutManager.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/scene/KeyboardObserver.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/scene/KeyboardReveal.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/scene/PaintHostView.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/scene/Nodes.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/scene/Reconciler.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/scene/NativePopover.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/scene/TopLayer.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/scene/Transform.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/scene/DockedSheet.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/scene/ZoomTransition.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/component/Frame0Cache.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/component/PrivacyScreen.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/component/Host.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/component/Host+Dispatch.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/component/Host+MemoryPressure.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/component/Host+Pointer.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/component/Host+PressFocus.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/component/Host+Session.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/component/Host+TopLayer.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/component/KeyboardHolder.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/component/PairUrl.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/component/TouchScrubber.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/component/ViewBase.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/component/ViewBase+Keyboard.mm"
  )

  if(IOS OR TVOS OR VISIONOS)
    list(APPEND _nv_apple_sources
      "${CMAKE_CURRENT_SOURCE_DIR}/uikit/SurfaceView.mm"
    )
  else()
    list(APPEND _nv_apple_sources
      "${CMAKE_CURRENT_SOURCE_DIR}/../../core/host-cxx/apple/fast_launch.m"
      "${CMAKE_CURRENT_SOURCE_DIR}/appkit/LabelField.mm"
      "${CMAKE_CURRENT_SOURCE_DIR}/appkit/SurfaceView.mm"
      "${CMAKE_CURRENT_SOURCE_DIR}/appkit/SurfaceView+DragDrop.mm"
      "${CMAKE_CURRENT_SOURCE_DIR}/appkit/WindowManager.mm"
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

  option(NV_ALLOW_PRIVATE_APIS "Probe Apple private SPIs at runtime; OFF strips them for strict App Store builds" ON)
  if(NOT NV_ALLOW_PRIVATE_APIS)
    target_compile_definitions(nv_backend_apple PUBLIC NV_ALLOW_PRIVATE_APIS=0)
    if(TARGET nv_host_cxx)
      target_compile_definitions(nv_host_cxx INTERFACE NV_ALLOW_PRIVATE_APIS=0)
    endif()
  endif()

  target_link_libraries(nv_backend_apple PUBLIC
    nv::host_cxx
    nv::runtime
    "-framework Foundation"
    "-framework QuartzCore"
    "-framework CoreGraphics"
    "-framework CoreImage"
    "-framework CoreText"
    "-framework ImageIO"
  )
  if(IOS OR TVOS OR VISIONOS)
    target_link_libraries(nv_backend_apple PUBLIC "-framework UIKit")
  else()
    target_link_libraries(nv_backend_apple PUBLIC
      "-framework Cocoa"
      "-framework Metal"
    )
  endif()

  # Keep Objective-C categories (e.g. `NvAppleComponentHost (Session)`, `NvAppKitSurfaceView (DragDrop)`).
  target_link_options(nv_backend_apple INTERFACE -ObjC)

  option(NV_APPLE_TESTS "Build macOS AppKit pixel tests for nv_backend_apple" OFF)
  if(NV_APPLE_TESTS AND APPLE AND NOT IOS AND NOT TVOS AND NOT VISIONOS)
    enable_testing()
    foreach(test IN ITEMS
        "borders_pixel BordersPixel"
        "filters_pixel FiltersPixel"
        "scroll_cull ScrollCull"
        "stacking_parity StackingParity"
        "sticky_position StickyPosition")
      separate_arguments(test)
      list(GET test 0 name)
      list(GET test 1 source)
      set(target "nv_apple_${name}_test")
      add_executable(${target} "${CMAKE_CURRENT_SOURCE_DIR}/Tests/${source}.mm")
      set_target_properties(${target} PROPERTIES
        CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON
        OBJCXX_STANDARD 20 OBJCXX_STANDARD_REQUIRED ON
      )
      target_compile_options(${target} PRIVATE -fobjc-arc -Wall -Wextra -Werror)
      target_include_directories(${target} PRIVATE
        "${CMAKE_CURRENT_SOURCE_DIR}/../../core/host-cxx/tests/support/include"
      )
      target_link_libraries(${target} PRIVATE nv_backend_apple)
      add_test(NAME ${target} COMMAND ${target})
    endforeach()
  endif()
endif()
