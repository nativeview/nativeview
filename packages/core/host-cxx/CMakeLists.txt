cmake_minimum_required(VERSION 3.20)
project(nv_host_cxx LANGUAGES C CXX)

include(GNUInstallDirs)

# Header-only C11 + C++20 NV host runtime: XXH64, little-endian codecs, table/scene readers.
add_library(nv_host_cxx INTERFACE)
add_library(nv::host_cxx ALIAS nv_host_cxx)
add_library(nativeview::host_cxx ALIAS nv_host_cxx)
set_target_properties(nv_host_cxx PROPERTIES EXPORT_NAME host_cxx)
target_include_directories(nv_host_cxx INTERFACE
  $<BUILD_INTERFACE:${CMAKE_CURRENT_SOURCE_DIR}/include>
  $<INSTALL_INTERFACE:${CMAKE_INSTALL_INCLUDEDIR}>
)
target_compile_features(nv_host_cxx INTERFACE c_std_11 cxx_std_20)
if(WIN32)
  target_link_libraries(nv_host_cxx INTERFACE ws2_32 dwmapi)
endif()

# Header-only showcase self-test and host-test helpers (`nv/host/testing/*.hpp`).
add_library(nv_host_test_support INTERFACE)
add_library(nv::host_test_support ALIAS nv_host_test_support)
target_include_directories(nv_host_test_support INTERFACE "${CMAKE_CURRENT_SOURCE_DIR}/tests/support/include")
target_link_libraries(nv_host_test_support INTERFACE nv_host_cxx)

option(NV_HOST_CXX_BUILD_TESTS "Build the nv_host_cxx test suite" ${PROJECT_IS_TOP_LEVEL})
option(NV_HOST_CXX_WITH_RUNTIME "Build and run live C++20 RuntimeSession tests linked against libnv_runtime" OFF)
option(NV_HOST_CXX_BUILD_BENCH "Build nv_host_cxx_bench (SceneReader / TableReader read path; JSON for cargo nv bench)" OFF)

if(NV_HOST_CXX_BUILD_BENCH)
  add_executable(nv_host_cxx_bench bench/read_path.cpp)
  set_target_properties(nv_host_cxx_bench PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nv_host_cxx_bench PRIVATE nv_host_cxx)
  if(MSVC)
    target_compile_options(nv_host_cxx_bench PRIVATE /W4 /WX /utf-8 $<$<COMPILE_LANGUAGE:CXX>:/EHsc>)
  else()
    target_compile_options(nv_host_cxx_bench PRIVATE -Wall -Wextra -Werror -pedantic -Wconversion -Wsign-conversion -Wshadow)
  endif()
endif()

if(NV_HOST_CXX_BUILD_TESTS)
  enable_testing()

  if(MSVC)
    set(_nv_host_warnings /W4 /WX /utf-8)
    set(_nv_host_cxx_flags $<$<COMPILE_LANGUAGE:CXX>:/EHsc>)
    set(_nv_host_sanitize "")
  else()
    set(_nv_host_warnings -Wall -Wextra -Werror -pedantic -Wconversion -Wsign-conversion -Wshadow)
    set(_nv_host_cxx_flags "")
    include(CheckCXXSourceCompiles)
    set(CMAKE_REQUIRED_FLAGS "-fsanitize=address,undefined")
    set(CMAKE_REQUIRED_LINK_OPTIONS "-fsanitize=address,undefined")
    check_cxx_source_compiles("int main() { return 0; }" NV_HOST_HAS_SANITIZERS)
    unset(CMAKE_REQUIRED_FLAGS)
    unset(CMAKE_REQUIRED_LINK_OPTIONS)
    set(_nv_host_sanitize "")
    if(NV_HOST_HAS_SANITIZERS)
      set(_nv_host_sanitize -fsanitize=address,undefined -fno-sanitize-recover=all -fno-omit-frame-pointer)
    endif()
  endif()

  add_executable(nv_host_c11_test tests/c11.c)
  set_target_properties(nv_host_c11_test PROPERTIES C_STANDARD 11 C_STANDARD_REQUIRED ON C_EXTENSIONS OFF)

  set(_nv_host_suites c11)
  foreach(_entry
    ascii:codec/ascii
    xxh64:codec/xxh64
    bin_codec:codec/bin
    wire_codec:codec/wire
    hot_patch:codec/hot_patch
    hot_patch_ws:codec/hot_patch_ws
    table_scene:scene/table
    session_mock:runtime/session_mock
    top_layer_policy:top_layer_policy
    close_key_press:scene/close_key_press
    generated:generated
    resource_users:scene/resource_users
    view_prealloc:runtime/view_prealloc
    font_variations_wide_color:scene/font_variations_wide_color
    leaf_measure:scene/leaf_measure
    transform:scene/transform
    box_borders:scene/box_borders
    flat_records:scene/flat_records
    validation_cache:scene/validation_cache
    trackpad:trackpad
    service_registry:runtime/service_registry
    clip_geometry:scene/clip_geometry
    sticky:scene/sticky
    scroll_snap:scene/scroll_snap
    focus_press:scene/focus_press
    keyboard_reveal:scene/keyboard_reveal
    environment:runtime/environment
    text_lines:runtime/text_lines
  )
    string(REPLACE ":" ";" _parts "${_entry}")
    list(GET _parts 0 _suite)
    list(GET _parts 1 _src)
    add_executable(nv_host_${_suite}_test tests/${_src}.cpp)
    set_target_properties(nv_host_${_suite}_test PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
    list(APPEND _nv_host_suites ${_suite})
  endforeach()

  foreach(_test IN LISTS _nv_host_suites)
    target_link_libraries(nv_host_${_test}_test PRIVATE nv_host_cxx)
    target_compile_options(nv_host_${_test}_test PRIVATE ${_nv_host_warnings} ${_nv_host_cxx_flags} ${_nv_host_sanitize})
    target_link_options(nv_host_${_test}_test PRIVATE ${_nv_host_sanitize})
    add_test(NAME nv_host_${_test} COMMAND nv_host_${_test}_test)
  endforeach()
  target_link_libraries(nv_host_hot_patch_test PRIVATE nv_host_test_support)
  target_link_libraries(nv_host_hot_patch_ws_test PRIVATE nv_host_test_support)
  # An answer that never comes ends the test server after 120 s. This limit is for a client that hangs itself.
  set_tests_properties(nv_host_hot_patch_ws PROPERTIES TIMEOUT 300)
  target_link_libraries(nv_host_flat_records_test PRIVATE nv_host_test_support)
  target_link_libraries(nv_host_sticky_test PRIVATE nv_host_test_support)
  target_link_libraries(nv_host_scroll_snap_test PRIVATE nv_host_test_support)
  target_link_libraries(nv_host_focus_press_test PRIVATE nv_host_test_support)
  target_link_libraries(nv_host_keyboard_reveal_test PRIVATE nv_host_test_support)

  # Heap allocation & copy-count guard (uses ASan malloc hooks when sanitized, global `operator new` otherwise).
  add_executable(nv_host_direct_hybrid_alloc_test tests/codec/direct_hybrid_alloc.cpp)
  set_target_properties(nv_host_direct_hybrid_alloc_test PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
  target_link_libraries(nv_host_direct_hybrid_alloc_test PRIVATE nv_host_cxx nv_host_test_support)
  target_compile_options(nv_host_direct_hybrid_alloc_test PRIVATE ${_nv_host_warnings} ${_nv_host_cxx_flags} ${_nv_host_sanitize})
  target_link_options(nv_host_direct_hybrid_alloc_test PRIVATE ${_nv_host_sanitize})
  add_test(NAME nv_host_direct_hybrid_alloc COMMAND nv_host_direct_hybrid_alloc_test)

  # Compile-time guards: invalid `field()` specs and non-UTF-8 `Key64::of` names must not compile.
  if(MSVC)
    set(_nv_host_syntax_only ${CMAKE_CXX_COMPILER} /nologo /std:c++20 /EHsc /utf-8 /Zs
        /I${CMAKE_CURRENT_SOURCE_DIR}/include ${CMAKE_CURRENT_SOURCE_DIR}/tests/compile_fail.cpp)
    set(_nv_host_def_flag /D)
  else()
    set(_nv_host_syntax_only ${CMAKE_CXX_COMPILER} -std=c++20 -fsyntax-only
        -I${CMAKE_CURRENT_SOURCE_DIR}/include ${CMAKE_CURRENT_SOURCE_DIR}/tests/compile_fail.cpp)
    set(_nv_host_def_flag -D)
  endif()
  add_test(NAME nv_host_compile_ok COMMAND ${_nv_host_syntax_only})
  foreach(_case BAD_FIELD_BITS BAD_FIELD_ZERO BAD_FIELD_WORD BAD_KEY)
    add_test(NAME nv_host_compile_fail_${_case} COMMAND ${_nv_host_syntax_only} ${_nv_host_def_flag}NV_EXPECT_${_case})
    set_tests_properties(nv_host_compile_fail_${_case} PROPERTIES WILL_FAIL TRUE)
  endforeach()

  # Every public header compiles on its own (includes what it uses), warnings as errors, with Qt's
  # keyword macros defined (`slots`, `signals`, `emit`: Qt hosts include these headers after
  # `<QObject>`). `jni.hpp` / `jni_bridge.hpp` / `jni_frame_packer.hpp` need a JDK's `jni.h` (covered by the Android
  # build) and `glib_helpers.hpp` needs GLib headers (covered by the GTK4 build).
  file(GLOB _nv_host_headers RELATIVE "${CMAKE_CURRENT_SOURCE_DIR}/include"
       "${CMAKE_CURRENT_SOURCE_DIR}/include/nv/host/*.hpp"
       "${CMAKE_CURRENT_SOURCE_DIR}/include/nv/host/detail/*.hpp")
  list(REMOVE_ITEM _nv_host_headers nv/host/jni.hpp nv/host/jni_bridge.hpp nv/host/jni_frame_packer.hpp)
  # Generated on demand, so a glob at configure time could miss it.
  list(APPEND _nv_host_headers nv/generated/nv_hot_patch.generated.hpp)
  foreach(_header ${_nv_host_headers})
    string(MAKE_C_IDENTIFIER "${_header}" _header_id)
    set(_header_tu "${CMAKE_CURRENT_BINARY_DIR}/header_checks/${_header_id}.cpp")
    file(WRITE "${_header_tu}" "#include <${_header}>\n")
    if(MSVC)
      set(_header_cmd ${CMAKE_CXX_COMPILER} /nologo /std:c++20 /EHsc /Zs ${_nv_host_warnings}
          "/Dslots=" "/Dsignals=public" "/Demit=" "/Dforeach=qt_foreach"
          /I${CMAKE_CURRENT_SOURCE_DIR}/include ${_header_tu})
    else()
      set(_header_cmd ${CMAKE_CXX_COMPILER} -std=c++20 -fsyntax-only ${_nv_host_warnings}
          "-Dslots=" "-Dsignals=public" "-Demit=" "-Dforeach=qt_foreach"
          -I${CMAKE_CURRENT_SOURCE_DIR}/include ${_header_tu})
    endif()
    add_test(NAME nv_host_header_${_header_id} COMMAND ${_header_cmd})
  endforeach()

  if(APPLE)
    enable_language(OBJCXX)
    set(_nv_host_objcxx_warnings -Wall -Wextra -Werror -Wconversion -Wsign-conversion -Wshadow)
    set(_apple_header_tu "${CMAKE_CURRENT_BINARY_DIR}/header_checks/nv_host_platform_apple_objc_hpp.mm")
    file(WRITE "${_apple_header_tu}" "#include <nv/host/platform/apple_objc.hpp>\n")
    add_test(NAME nv_host_header_nv_host_platform_apple_objc_hpp_objcxx
             COMMAND ${CMAKE_OBJCXX_COMPILER} -std=c++20 -fobjc-arc -fsyntax-only ${_nv_host_objcxx_warnings}
                     -I${CMAKE_CURRENT_SOURCE_DIR}/include ${_apple_header_tu})

    add_executable(nv_host_apple_objc_test tests/apple_objc.mm)
    set_target_properties(nv_host_apple_objc_test PROPERTIES OBJCXX_STANDARD 20 OBJCXX_STANDARD_REQUIRED ON OBJCXX_EXTENSIONS OFF)
    target_link_libraries(nv_host_apple_objc_test PRIVATE nv_host_cxx "-framework Foundation" "-framework CoreFoundation")
    if(NOT IOS)
      target_link_libraries(nv_host_apple_objc_test PRIVATE "-framework AppKit")
    else()
      target_link_libraries(nv_host_apple_objc_test PRIVATE "-framework UIKit")
    endif()
    target_compile_options(nv_host_apple_objc_test PRIVATE -fobjc-arc ${_nv_host_objcxx_warnings} ${_nv_host_sanitize})
    target_link_options(nv_host_apple_objc_test PRIVATE ${_nv_host_sanitize})
    add_test(NAME nv_host_apple_objc COMMAND nv_host_apple_objc_test)
  endif()

  if(NV_HOST_CXX_WITH_RUNTIME)
    include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvRuntime.cmake")
    foreach(_entry
      runtime_session:runtime/session
      runtime_hooks:runtime/hooks
      runtime_set_position:runtime/set_position
      router_transport:runtime/router_transport
      runtime_scene_builder:runtime/scene_builder
      box_shape:runtime/box_shape
      retained_tree:retained_tree/core
      retained_tree_batch:retained_tree/batch
      retained_tree_chrome:retained_tree/chrome
      retained_tree_contents:retained_tree/contents
      retained_tree_top_layer:retained_tree/top_layer
      scene_text_slab:scene/text_slab
      window_manager:runtime/window_manager
      component_registry:runtime/component_registry
      managed_window_ops:runtime/managed_window_ops
    )
      string(REPLACE ":" ";" _parts "${_entry}")
      list(GET _parts 0 _suite)
      list(GET _parts 1 _src)
      set(_target nv_host_${_suite}_test)
      add_executable(${_target} tests/${_src}.cpp)
      set_target_properties(${_target} PROPERTIES
        CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
      target_include_directories(${_target} PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/tests/support/include")
      target_link_libraries(${_target} PRIVATE nv_host_cxx nv::runtime)
      if(NOT NV_RUNTIME_NO_DEFAULT_FEATURES)
        target_compile_definitions(${_target} PRIVATE NV_RUNTIME_TEST_HAS_WIRE=1)
      endif()
      target_compile_options(${_target} PRIVATE ${_nv_host_warnings} ${_nv_host_cxx_flags} ${_nv_host_sanitize})
      target_link_options(${_target} PRIVATE ${_nv_host_sanitize})
      add_test(NAME nv_host_${_suite} COMMAND ${_target})
    endforeach()

    # Retained-view host stack (`Nv02Writer`, `RetainedTree`, `HostSession`, app modules).
    include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvHostFixtures.cmake")
    nv_add_app_module_fixtures(nv_host_fixture)
    foreach(_entry
      runtime:runtime/core
      session:runtime/retained_session
      policy:runtime/policy
      events:runtime/events
    )
      string(REPLACE ":" ";" _parts "${_entry}")
      list(GET _parts 0 _suite)
      list(GET _parts 1 _src)
      set(_target nv_host_${_suite}_test)
      add_executable(${_target} tests/${_src}.cpp)
      set_target_properties(${_target} PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON CXX_EXTENSIONS OFF)
      target_include_directories(${_target} PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/tests/support/include")
      target_link_libraries(${_target} PRIVATE nv_host_cxx nv::runtime)
      nv_use_app_module_fixtures(${_target} nv_host_fixture)
      if(NOT NV_RUNTIME_NO_DEFAULT_FEATURES)
        target_compile_definitions(${_target} PRIVATE NV_RUNTIME_TEST_HAS_WIRE=1)
      endif()
      target_compile_options(${_target} PRIVATE ${_nv_host_warnings} ${_nv_host_cxx_flags} ${_nv_host_sanitize})
      target_link_options(${_target} PRIVATE ${_nv_host_sanitize})
      add_test(NAME nv_host_${_suite} COMMAND ${_target})
    endforeach()
  endif()
endif()
