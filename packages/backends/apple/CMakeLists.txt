cmake_minimum_required(VERSION 3.24)
project(nve_backend_apple LANGUAGES C CXX OBJC OBJCXX)

if(NOT TARGET nve_backend_apple)
  set(_nve_apple_core_dir "${CMAKE_CURRENT_SOURCE_DIR}/Sources/NveAppleCore")

  set(_nve_apple_sources
    "${_nve_apple_core_dir}/nve_apple_cg_draw_core.m"
    "${_nve_apple_core_dir}/nve_apple_image_decoder.m"
    "${_nve_apple_core_dir}/nve_apple_image_core.m"
    "${_nve_apple_core_dir}/nve_apple_text_core.m"
    "${_nve_apple_core_dir}/nve_apple_text_hints_core.m"
    "${CMAKE_CURRENT_SOURCE_DIR}/NveAppleImageCache.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NveAppleValueBridge.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NveAppleSupport.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NveAppleTextLayout.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NveAppleTextInputHints.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NveAppleKeyboardObserver.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NveAppleCanvasView.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NveAppleSvgView.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NveAppleSceneNodes.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NveAppleSceneReconciler.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NveAppleTopLayer.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NveAppleComponentHost.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NveAppleComponentHost+MemoryPressure.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NveAppleComponentHost+Session.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NveAppleComponentHost+TopLayer.mm"
    "${CMAKE_CURRENT_SOURCE_DIR}/NveAppleComponentViewBase.mm"
  )

  if(IOS)
    list(APPEND _nve_apple_sources
      "${CMAKE_CURRENT_SOURCE_DIR}/NveUiKitSurfaceView.mm"
    )
  else()
    list(APPEND _nve_apple_sources
      "${CMAKE_CURRENT_SOURCE_DIR}/NveMacInputField.mm"
      "${CMAKE_CURRENT_SOURCE_DIR}/NveMacLabelField.mm"
      "${CMAKE_CURRENT_SOURCE_DIR}/NveAppKitSurfaceView.mm"
      "${CMAKE_CURRENT_SOURCE_DIR}/NveAppKitSurfaceView+DragDrop.mm"
    )
  endif()

  add_library(nve_backend_apple STATIC ${_nve_apple_sources})
  add_library(nve::backend_apple ALIAS nve_backend_apple)

  set_target_properties(nve_backend_apple PROPERTIES
    C_STANDARD 11 C_STANDARD_REQUIRED ON
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON
    OBJC_STANDARD 11 OBJC_STANDARD_REQUIRED ON
    OBJCXX_STANDARD 20 OBJCXX_STANDARD_REQUIRED ON
  )

  target_include_directories(nve_backend_apple PUBLIC
    "${CMAKE_CURRENT_SOURCE_DIR}"
    "${_nve_apple_core_dir}/include"
  )
  target_compile_options(nve_backend_apple PRIVATE -fobjc-arc -Wall -Wextra -Werror)

  target_link_libraries(nve_backend_apple PUBLIC
    nve::runtime
    "-framework Foundation"
    "-framework QuartzCore"
    "-framework CoreGraphics"
    "-framework CoreText"
    "-framework ImageIO"
  )
  if(IOS)
    target_link_libraries(nve_backend_apple PUBLIC "-framework UIKit")
  else()
    target_link_libraries(nve_backend_apple PUBLIC "-framework Cocoa")
  endif()

  # Transitional M3b PRIVATE links until M4-1 evicts svg/canvas into component plugins.
  target_link_libraries(nve_backend_apple PRIVATE
    nve::canvas_cxx
    nve::svg_cxx
  )

  # Keep Objective-C categories (e.g. `NveAppleComponentHost (Session)`, `NveAppKitSurfaceView (DragDrop)`).
  target_link_options(nve_backend_apple INTERFACE -ObjC)
endif()
