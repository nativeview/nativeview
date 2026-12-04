cmake_minimum_required(VERSION 3.20)
project(nv_widgets_windows LANGUAGES C CXX)

# `NvWidgetsWindows` — zero-dependency streaming Adaptive Cards 1.5 emitter, portable
# `WidgetProviderCore` + C ABI bridge, and `#ifdef _WIN32` C++/WinRT MSIX `IWidgetProvider` /
# `IWidgetProvider2` + `WidgetsHost` (`0x001D`) leaf.
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvCodegen.cmake")
nv_ensure_abi_codegen()

option(NV_WIDGETS_WINDOWS_BUILD_TESTS "Build the nv_widgets_windows test suite" ${PROJECT_IS_TOP_LEVEL})

if(NOT TARGET nv::svg_windows)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../svg/windows" "${CMAKE_CURRENT_BINARY_DIR}/nv_svg_windows")
endif()
if(NOT TARGET nv::gauge_windows)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../gauge/windows" "${CMAKE_CURRENT_BINARY_DIR}/nv_gauge_windows")
endif()
if(NOT TARGET nv::progress_windows)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../progress/windows" "${CMAKE_CURRENT_BINARY_DIR}/nv_progress_windows")
endif()
if(NOT TARGET nv::date_text_windows)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../date-text/windows" "${CMAKE_CURRENT_BINARY_DIR}/nv_date_text_windows")
endif()
if(NOT TARGET nv::toggle_windows)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../toggle/windows" "${CMAKE_CURRENT_BINARY_DIR}/nv_toggle_windows")
endif()
if(NOT TARGET nv::adaptive_paint_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../adaptive-paint/cxx" "${CMAKE_CURRENT_BINARY_DIR}/nv_adaptive_paint_cxx")
endif()
if(NOT TARGET nv::media_fit_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../media-fit/cxx" "${CMAKE_CURRENT_BINARY_DIR}/nv_media_fit_cxx")
endif()
if(NOT TARGET nv::image_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../image/cxx" "${CMAKE_CURRENT_BINARY_DIR}/nv_image_cxx")
endif()
if(NOT TARGET nv::linking_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../linking/cxx" "${CMAKE_CURRENT_BINARY_DIR}/nv_linking_cxx")
endif()

if(NOT TARGET nv_widgets_windows)
  add_library(nv_widgets_windows INTERFACE)
  add_library(nv::widgets_windows ALIAS nv_widgets_windows)
  target_include_directories(nv_widgets_windows INTERFACE
    "${CMAKE_CURRENT_SOURCE_DIR}/include"
    "${CMAKE_CURRENT_SOURCE_DIR}/../include"
    "${CMAKE_CURRENT_SOURCE_DIR}/../cxx/include")
  target_link_libraries(nv_widgets_windows INTERFACE
    nv::host_cxx
    nv::adaptive_paint_cxx
    nv::media_fit_cxx
    nv::image_cxx
    nv::linking_cxx
    nv::svg_windows
    nv::gauge_windows
    nv::progress_windows
    nv::date_text_windows
    nv::toggle_windows)
  target_compile_features(nv_widgets_windows INTERFACE cxx_std_20)
endif()

if(NV_WIDGETS_WINDOWS_BUILD_TESTS)
  enable_testing()
  if(MSVC)
    set(_nv_win_warnings /W4 /WX /utf-8 /Zc:__cplusplus /permissive- $<$<COMPILE_LANGUAGE:CXX>:/EHsc>)
  else()
    set(_nv_win_warnings -Wall -Wextra -Werror -pedantic -Wconversion -Wsign-conversion -Wshadow)
  endif()

  add_executable(nv_widgets_windows_emitter_test tests/test_adaptive_card_emitter.cpp)
  set_target_properties(nv_widgets_windows_emitter_test PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nv_widgets_windows_emitter_test PRIVATE nv::widgets_windows)
  target_compile_options(nv_widgets_windows_emitter_test PRIVATE ${_nv_win_warnings})
  add_test(NAME nv_widgets_windows_emitter COMMAND nv_widgets_windows_emitter_test)

  add_executable(nv_widgets_windows_provider_test tests/test_widget_provider.cpp)
  set_target_properties(nv_widgets_windows_provider_test PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nv_widgets_windows_provider_test PRIVATE nv::widgets_windows)
  target_compile_options(nv_widgets_windows_provider_test PRIVATE ${_nv_win_warnings})
  add_test(NAME nv_widgets_windows_provider COMMAND nv_widgets_windows_provider_test)

  # Standalone header self-containment checks: one independent TU per header.
  set(_hdr_list
    "nv/widgets/windows/json_writer.hpp"
    "nv/widgets/windows/detail/json_parse.hpp"
    "nv/widgets/windows/color_map.hpp"
    "nv/widgets/windows/widget_codec.hpp"
    "nv/widgets/windows/customization_card.hpp"
    "nv/widgets/windows/detail/table_adapters.hpp"
    "nv/widgets/windows/detail/emitter_helpers.hpp"
    "nv/widgets/windows/adaptive_card_emitter.hpp"
    "nv/widgets/windows/widget_c_bridge.hpp"
    "nv/widgets/windows/widget_provider_core.hpp"
    "nv/widgets/windows/winrt_provider.hpp"
    "nv/widgets/windows/winrt_host.hpp")
  set(_hdr_tus)
  set(_hdr_idx 0)
  foreach(_hdr IN LISTS _hdr_list)
    set(_tu "${CMAKE_CURRENT_BINARY_DIR}/header_check_${_hdr_idx}.cpp")
    file(WRITE "${_tu}" "#include <${_hdr}>\n")
    list(APPEND _hdr_tus "${_tu}")
    math(EXPR _hdr_idx "${_hdr_idx} + 1")
  endforeach()
  add_library(nv_widgets_windows_hdr_check OBJECT ${_hdr_tus})
  set_target_properties(nv_widgets_windows_hdr_check PROPERTIES
    CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nv_widgets_windows_hdr_check PRIVATE nv::widgets_windows)
  target_compile_options(nv_widgets_windows_hdr_check PRIVATE ${_nv_win_warnings})
endif()
