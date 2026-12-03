cmake_minimum_required(VERSION 3.24)
project(nve_backend_windows LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NveHostStack.cmake")

if(MSVC)
  set(_nve_win_backend_warnings /W4 /Zc:__cplusplus /utf-8 /permissive-)
else()
  set(_nve_win_backend_warnings -Wall -Wextra -Werror)
endif()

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
      NveWinD2DSvg.cpp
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
  target_compile_options(nve_backend_windows PRIVATE ${_nve_win_backend_warnings})
  target_link_libraries(nve_backend_windows PUBLIC
    nve::host_cxx
    nve::runtime
  )
  # Transitional M3b PRIVATE links until M4-4 evicts svg/canvas into component plugins.
  target_link_libraries(nve_backend_windows PRIVATE
    nve::canvas_cxx
    nve::svg_cxx
  )
endif()
