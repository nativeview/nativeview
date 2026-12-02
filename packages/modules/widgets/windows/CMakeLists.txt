cmake_minimum_required(VERSION 3.20)
project(nve_widgets_windows LANGUAGES C CXX)

# `NveWidgetsWindows` — zero-dependency streaming Adaptive Cards 1.5 emitter, portable
# `WidgetProviderCore` + C ABI bridge, and `#ifdef _WIN32` C++/WinRT MSIX `IWidgetProvider` /
# `IWidgetProvider2` + `WidgetsHost` (`0x001A`) leaf.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NveCodegen.cmake")
nve_ensure_abi_codegen()

option(NVE_WIDGETS_WINDOWS_BUILD_TESTS "Build the nve_widgets_windows test suite" ${PROJECT_IS_TOP_LEVEL})

if(NOT TARGET nve::svg_windows)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../svg/windows" "${CMAKE_CURRENT_BINARY_DIR}/nve_svg_windows")
endif()
if(NOT TARGET nve::gauge_windows)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../gauge/windows" "${CMAKE_CURRENT_BINARY_DIR}/nve_gauge_windows")
endif()
if(NOT TARGET nve::progress_windows)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../progress/windows" "${CMAKE_CURRENT_BINARY_DIR}/nve_progress_windows")
endif()
if(NOT TARGET nve::date_text_windows)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../date-text/windows" "${CMAKE_CURRENT_BINARY_DIR}/nve_date_text_windows")
endif()
if(NOT TARGET nve::toggle_windows)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../toggle/windows" "${CMAKE_CURRENT_BINARY_DIR}/nve_toggle_windows")
endif()

if(NOT TARGET nve_widgets_windows)
  add_library(nve_widgets_windows INTERFACE)
  add_library(nve::widgets_windows ALIAS nve_widgets_windows)
  target_include_directories(nve_widgets_windows INTERFACE
    "${CMAKE_CURRENT_SOURCE_DIR}/include"
    "${CMAKE_CURRENT_SOURCE_DIR}/../include"
    "${CMAKE_CURRENT_SOURCE_DIR}/../cxx/include")
  target_link_libraries(nve_widgets_windows INTERFACE
    nve::host_cxx
    nve::svg_windows
    nve::gauge_windows
    nve::progress_windows
    nve::date_text_windows
    nve::toggle_windows)
  target_compile_features(nve_widgets_windows INTERFACE cxx_std_20)
endif()

if(NVE_WIDGETS_WINDOWS_BUILD_TESTS)
  enable_testing()
  if(MSVC)
    set(_nve_win_warnings /W4 /WX /utf-8 /Zc:__cplusplus /permissive- $<$<COMPILE_LANGUAGE:CXX>:/EHsc>)
  else()
    set(_nve_win_warnings -Wall -Wextra -Werror -pedantic -Wconversion -Wsign-conversion -Wshadow)
  endif()

  add_executable(nve_widgets_windows_emitter_test tests/test_adaptive_card_emitter.cpp)
  set_target_properties(nve_widgets_windows_emitter_test PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nve_widgets_windows_emitter_test PRIVATE nve::widgets_windows)
  target_compile_options(nve_widgets_windows_emitter_test PRIVATE ${_nve_win_warnings})
  add_test(NAME nve_widgets_windows_emitter COMMAND nve_widgets_windows_emitter_test)

  add_executable(nve_widgets_windows_provider_test tests/test_widget_provider.cpp)
  set_target_properties(nve_widgets_windows_provider_test PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nve_widgets_windows_provider_test PRIVATE nve::widgets_windows)
  target_compile_options(nve_widgets_windows_provider_test PRIVATE ${_nve_win_warnings})
  add_test(NAME nve_widgets_windows_provider COMMAND nve_widgets_windows_provider_test)

  # Standalone header self-containment checks across all public headers.
  set(_hdr_tu "${CMAKE_CURRENT_BINARY_DIR}/header_check_widgets_windows.cpp")
  file(WRITE "${_hdr_tu}"
    "#include <nve/widgets/windows/json_writer.hpp>\n"
    "#include <nve/widgets/windows/detail/json_parse.hpp>\n"
    "#include <nve/widgets/windows/color_map.hpp>\n"
    "#include <nve/widgets/windows/widget_codec.hpp>\n"
    "#include <nve/widgets/windows/customization_card.hpp>\n"
    "#include <nve/widgets/windows/detail/emitter_helpers.hpp>\n"
    "#include <nve/widgets/windows/adaptive_card_emitter.hpp>\n"
    "#include <nve/widgets/windows/widget_c_bridge.hpp>\n"
    "#include <nve/widgets/windows/widget_provider_core.hpp>\n"
    "#include <nve/widgets/windows/winrt_provider.hpp>\n"
    "#include <nve/widgets/windows/winrt_host.hpp>\n")
  add_library(nve_widgets_windows_hdr_check OBJECT "${_hdr_tu}")
  set_target_properties(nve_widgets_windows_hdr_check PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nve_widgets_windows_hdr_check PRIVATE nve::widgets_windows)
  target_compile_options(nve_widgets_windows_hdr_check PRIVATE ${_nve_win_warnings})
endif()
