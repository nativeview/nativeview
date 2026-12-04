cmake_minimum_required(VERSION 3.24)
project(nve_backend_windows LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveHostStack.cmake")
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveDesktopToolkits.cmake")

if(NOT TARGET nve_backend_windows)
  # Portable core (retained visual tree + runtime controller + window manager): builds on every OS.
  add_library(nve_backend_windows STATIC
    NveWinVisualTree.cpp
    NveWinHost.cpp
    NveWinOverlay.cpp
    NveWinFocus.cpp
    NveWinWindowManager.cpp
  )
  add_library(nve::backend_windows ALIAS nve_backend_windows)

  set_target_properties(nve_backend_windows PROPERTIES
    CXX_STANDARD 20
    CXX_STANDARD_REQUIRED ON
  )

  if(WIN32)
    # Win32 window, Direct2D / DirectWrite / WIC painting, native EDIT overlays + IME + UIA hooks.
    target_sources(nve_backend_windows PRIVATE
      NveWinHostWindow.cpp
      NveWinHostWindowA11y.cpp
      NveWinHostWindowMessages.cpp
      NveWinTextInputs.cpp
      NveWinD2DRenderer.cpp
      NveWinD2DMedia.cpp
      NveWinD2DShadow.cpp
    )
    target_compile_definitions(nve_backend_windows PUBLIC
      NOMINMAX
      WIN32_LEAN_AND_MEAN
      UNICODE
      _UNICODE
    )
    target_link_libraries(nve_backend_windows PUBLIC
      d2d1
      dxguid
      dwrite
      windowscodecs
      ole32
      oleaut32
      user32
      gdi32
      comctl32
      shell32
      shlwapi
      crypt32
      imm32
    )
  endif()

  target_include_directories(nve_backend_windows PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}")
  nve_set_desktop_warnings(nve_backend_windows)
  target_link_libraries(nve_backend_windows PUBLIC
    nve::host_cxx
    nve::runtime
  )
endif()
