cmake_minimum_required(VERSION 3.24)
project(nv_backend_windows LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvHostStack.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvDesktopToolkits.cmake")

if(NOT TARGET nv_backend_windows)
  # Portable core (retained visual tree + runtime controller + window manager): builds on every OS.
  add_library(nv_backend_windows STATIC
    VisualTree.cpp
    VisualTreeDamage.cpp
    VisualTreeStacking.cpp
    PaintFrame.cpp
    Host.cpp
    Overlay.cpp
    Focus.cpp
    WindowManager.cpp
  )
  add_library(nv::backend_windows ALIAS nv_backend_windows)

  set_target_properties(nv_backend_windows PROPERTIES
    CXX_STANDARD 20
    CXX_STANDARD_REQUIRED ON
  )

  if(WIN32)
    # Win32 window, Direct2D / DirectWrite painting, generic native child-HWND + UIA hooks.
    target_sources(nv_backend_windows PRIVATE
      HostWindow.cpp
      HostWindowA11y.cpp
      HostWindowMessages.cpp
      HostWindowPointer.cpp
      D2DRenderer.cpp
      D2DBorders.cpp
      D2DBlendMask.cpp
      D2DShadow.cpp
      D2DPaintCache.cpp
      OffscreenCapture.cpp
    )
    target_compile_definitions(nv_backend_windows PUBLIC
      NOMINMAX
      WIN32_LEAN_AND_MEAN
      UNICODE
      _UNICODE
    )
    target_link_libraries(nv_backend_windows PUBLIC
      d2d1
      dwmapi
      dxguid
      dwrite
      ole32
      oleaut32
      user32
      gdi32
      comctl32
      shell32
      imm32
      windowscodecs
    )
  endif()

  target_include_directories(nv_backend_windows PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}/include")
  nv_set_desktop_warnings(nv_backend_windows)
  target_link_libraries(nv_backend_windows PUBLIC
    nv::host_cxx
    nv::runtime
  )
endif()
