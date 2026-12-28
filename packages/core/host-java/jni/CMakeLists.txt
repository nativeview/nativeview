cmake_minimum_required(VERSION 3.22)
project(nv_host_java_jni LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)

get_filename_component(NV_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../.." ABSOLUTE)
set(NV_HOST_JAVA_SRC "${NV_REPO_ROOT}/packages/core/host-java/src/main/java")

option(NV_ENABLE_COMPANION "Retain extra exported JNI symbols from a unified prebuilt nv::runtime staticlib" OFF)
option(NV_RUNTIME_WHOLE_ARCHIVE "Link static nv::runtime with whole-archive symbol retention" OFF)
option(NV_ANDROID_SHARED_RUNTIME "Link nv_android_shell dynamically against shared libnv_runtime (one runtime per app)" ON)

# `nv::runtime` / `nv::runtime_shared` + `nv/host/*` headers (`RuntimeSession`, generated ABI).
include("${NV_REPO_ROOT}/cxx/cmake/NvRuntime.cmake")
include("${NV_REPO_ROOT}/packages/modules/image/cxx/NvImageCacheCAbi.cmake")

# Generated from `packages/modules/*/src/spec.rs` by `cargo xtask codegen abi`:
# provides `NV_ANDROID_DIRECT_JNI_SOURCES`, `NV_ANDROID_DIRECT_JNI_INCLUDES`, and
# `NV_ANDROID_DIRECT_KOTLIN_SPECS`.
include("${NV_REPO_ROOT}/cxx/cmake/NvAndroidDirectJni.generated.cmake")

# Optional semicolon-separated NV module list (`-DNV_MODULES=image;linking;...`).
# When unset or empty (standalone CMake / JVM suites), defaults to the full Android JNI set.
set(NV_MODULES "" CACHE STRING "Optional semicolon-separated NV modules to compile into nv_android_shell (empty = full set)")

set(_nv_android_selected_modules "")
foreach(_raw_mod IN LISTS NV_MODULES)
  string(STRIP "${_raw_mod}" _mod)
  string(TOLOWER "${_mod}" _mod)
  string(REPLACE "_" "-" _mod "${_mod}")
  if(NOT _mod STREQUAL "")
    list(APPEND _nv_android_selected_modules "${_mod}")
  endif()
endforeach()
list(REMOVE_DUPLICATES _nv_android_selected_modules)

set(_nv_android_prune_modules FALSE)
if(_nv_android_selected_modules)
  set(_nv_android_prune_modules TRUE)
endif()

set(_nv_android_module_jni_sources "")
if(_nv_android_prune_modules)
  foreach(_src IN LISTS NV_ANDROID_DIRECT_JNI_SOURCES)
    if(_src MATCHES "/packages/modules/([^/]+)/")
      string(TOLOWER "${CMAKE_MATCH_1}" _src_mod)
      string(REPLACE "_" "-" _src_mod "${_src_mod}")
      if(_src_mod IN_LIST _nv_android_selected_modules)
        list(APPEND _nv_android_module_jni_sources "${_src}")
      endif()
    endif()
  endforeach()
else()
  list(APPEND _nv_android_module_jni_sources ${NV_ANDROID_DIRECT_JNI_SOURCES})
endif()

# Extra handwritten JNI module leaves (image cache, linking, share, splash, web-auth, gpu-canvas, updater).
foreach(_entry
  "image:${NV_REPO_ROOT}/packages/modules/image/android/jni/Cache.cpp"
  "linking:${NV_REPO_ROOT}/packages/modules/linking/android/jni/Core.cpp"
  "share:${NV_REPO_ROOT}/packages/modules/share/android/jni/Core.cpp"
  "splash:${NV_REPO_ROOT}/packages/modules/splash/android/jni/Core.cpp"
  "web-auth:${NV_REPO_ROOT}/packages/modules/web-auth/android/jni/Core.cpp"
  "gpu-canvas:${NV_REPO_ROOT}/packages/modules/gpu-canvas/android/jni/Core.cpp"
  "updater:${NV_REPO_ROOT}/packages/modules/updater/android/jni/bridge.cpp"
)
  string(FIND "${_entry}" ":" _sep_idx)
  string(SUBSTRING "${_entry}" 0 ${_sep_idx} _entry_mod)
  math(EXPR _path_idx "${_sep_idx} + 1")
  string(SUBSTRING "${_entry}" ${_path_idx} -1 _entry_src)
  if(NOT _nv_android_prune_modules OR _entry_mod IN_LIST _nv_android_selected_modules)
    list(APPEND _nv_android_module_jni_sources "${_entry_src}")
  endif()
endforeach()

add_library(nv_android_shell SHARED
  Runtime.cpp
  Scene.cpp
  BoxShape.cpp
  Events.cpp
  EventSlabs.cpp
  LeafMeasurer.cpp
  Direct.cpp
  Router.cpp
  ${_nv_android_module_jni_sources}
)
add_library(nv::host_java_jni ALIAS nv_android_shell)
add_library(nativeview::host_java_jni ALIAS nv_android_shell)
target_include_directories(nv_android_shell PRIVATE
  "${NV_REPO_ROOT}/packages/modules/image/cxx/include"
  "${NV_REPO_ROOT}/packages/modules/updater/cxx/include"
  ${NV_ANDROID_DIRECT_JNI_INCLUDES}
)
if(NOT MSVC)
  target_compile_options(nv_android_shell PRIVATE -Wall -Wextra -Werror)
endif()
if(ANDROID)
  # Google Play Android 15+ 16 KB page-size alignment for PT_LOAD segments.
  target_link_options(nv_android_shell PRIVATE "-Wl,-z,max-page-size=16384")
endif()
set(_nv_use_shared_runtime FALSE)
if(NV_ANDROID_SHARED_RUNTIME AND NOT NV_ENABLE_COMPANION AND NOT NV_RUNTIME_WHOLE_ARCHIVE AND NOT NV_RUNTIME_SKIP_CARGO)
  if(NOT NV_RUNTIME_PREBUILT_LIB OR NV_RUNTIME_PREBUILT_LIB MATCHES "\\.(dylib|so|dll)$")
    set(_nv_use_shared_runtime TRUE)
  endif()
endif()

if(_nv_use_shared_runtime)
  nv_ensure_runtime_shared()
  target_link_libraries(nv_android_shell PRIVATE nv::runtime_shared nv::image_cache_cabi)
  if(APPLE)
    set_property(TARGET nv_android_shell APPEND PROPERTY BUILD_RPATH "@loader_path")
    set_property(TARGET nv_android_shell APPEND PROPERTY INSTALL_RPATH "@loader_path")
  elseif(UNIX AND NOT ANDROID)
    set_property(TARGET nv_android_shell APPEND PROPERTY BUILD_RPATH "$ORIGIN")
    set_property(TARGET nv_android_shell APPEND PROPERTY INSTALL_RPATH "$ORIGIN")
  endif()
  add_custom_command(TARGET nv_android_shell POST_BUILD
    COMMAND "${CMAKE_COMMAND}" -E copy_if_different
      "$<TARGET_FILE:nv::runtime_shared>"
      "$<TARGET_FILE_DIR:nv_android_shell>/$<TARGET_FILE_NAME:nv::runtime_shared>"
    COMMENT "Copying libnv_runtime alongside nv_android_shell")
else()
  get_target_property(_nv_rt_target_type nv_runtime TYPE)
  if((NV_ENABLE_COMPANION OR NV_RUNTIME_WHOLE_ARCHIVE) AND _nv_rt_target_type STREQUAL "STATIC_LIBRARY")
    # Whole-archive links keep extra JNI symbols (e.g. Companion/barcode entrypoints) exported from
    # a unified prebuilt staticlib inside the single `libnv_android_shell` shared library.
    target_link_libraries(nv_android_shell PRIVATE "$<LINK_LIBRARY:WHOLE_ARCHIVE,nv::runtime>" nv::image_cache_cabi)
  else()
    target_link_libraries(nv_android_shell PRIVATE nv::runtime nv::image_cache_cabi)
  endif()
endif()
if(NOT NV_RUNTIME_SKIP_CARGO)
  add_custom_command(TARGET nv_android_shell POST_BUILD
    COMMAND "${CMAKE_COMMAND}" -E copy_if_different
      "$<TARGET_FILE:nv::image_cache_cabi>"
      "$<TARGET_FILE_DIR:nv_android_shell>/$<TARGET_FILE_NAME:nv::image_cache_cabi>"
    COMMENT "Copying libnativeview_image alongside nv_android_shell")
endif()

if(NOT ANDROID)
  # Desktop build: the same JNI library runs under a real JVM for the end-to-end suites.
  find_package(JNI REQUIRED)
  target_include_directories(nv_android_shell PRIVATE ${JNI_INCLUDE_DIRS})

  include(CTest)
  if(BUILD_TESTING)
    target_sources(nv_android_shell PRIVATE tests/alloc_counter.cpp)
    include("${NV_REPO_ROOT}/cxx/cmake/NvModuleCxx.cmake")
    nv_add_module_test(nv_image_cache_zero_alloc_test
      SOURCES
        "${NV_REPO_ROOT}/packages/modules/image/android/jni/Cache.cpp"
        "${NV_REPO_ROOT}/packages/modules/image/android/jni/tests/cache_zero_alloc.cpp")
    target_include_directories(nv_image_cache_zero_alloc_test PRIVATE
      ${JNI_INCLUDE_DIRS}
      "${NV_REPO_ROOT}/packages/modules/image/cxx/include"
      "${NV_REPO_ROOT}/packages/core/host-cxx/include")
    find_package(Java 11 REQUIRED COMPONENTS Runtime Development)
    find_program(NV_CARGO cargo HINTS "$ENV{CARGO_HOME}/bin" "$ENV{HOME}/.cargo/bin" REQUIRED)

    # Real NV02 frames from the production `NodeStore` + standard tables.
    set(NV_FIXTURES "${CMAKE_CURRENT_BINARY_DIR}/fixtures")
    set(_nv_fixture_files
      "${NV_FIXTURES}/showcase_1.nv02" "${NV_FIXTURES}/showcase_2.nv02"
      "${NV_FIXTURES}/showcase_3.nv02" "${NV_FIXTURES}/showcase_4.nv02"
      "${NV_FIXTURES}/hot_v1.nv02" "${NV_FIXTURES}/hot_v2.nv02" "${NV_FIXTURES}/showcase.ids")
    add_custom_command(
      OUTPUT ${_nv_fixture_files}
      COMMAND "${NV_CARGO}" run --locked -q -p nativeview-host-fixtures -- "${NV_FIXTURES}"
      WORKING_DIRECTORY "${NV_REPO_ROOT}"
      DEPENDS "${NV_REPO_ROOT}/packages/tools/host-fixtures/src/main.rs"
      COMMENT "Writing NV02 host fixtures"
      VERBATIM)
    add_custom_target(nativeview_host_fixtures ALL DEPENDS ${_nv_fixture_files})

    function(nv_mock_app name)
      add_library(${name} MODULE tests/mock_app.cpp)
      target_include_directories(${name} PRIVATE "${NV_REPO_ROOT}/packages/core/host-cxx/include")
      target_compile_definitions(${name} PRIVATE ${ARGN})
      target_compile_options(${name} PRIVATE -Wall -Wextra -Werror -fvisibility=hidden)
      add_dependencies(${name} nativeview_host_fixtures)
    endfunction()
    nv_mock_app(nv_mock_showcase
      NV_MOCK_FRAME="${NV_FIXTURES}/showcase_1.nv02" NV_MOCK_NEXT_FRAME="${NV_FIXTURES}/showcase_2.nv02")
    nv_mock_app(nv_mock_layout_only
      NV_MOCK_FRAME="${NV_FIXTURES}/showcase_1.nv02" NV_MOCK_WITH_LAYOUT=1 NV_MOCK_NO_COMPONENT=1)
    nv_mock_app(nv_mock_hot_v1 NV_MOCK_FRAME="${NV_FIXTURES}/hot_v1.nv02")
    nv_mock_app(nv_mock_hot_v2 NV_MOCK_FRAME="${NV_FIXTURES}/hot_v2.nv02")
    nv_mock_app(nv_mock_bad_iface NV_MOCK_BAD_IFACE=1)

    # JVM suites: `io.github.nativeview.host` + generated tables/ABI + the tests, compiled with `javac`.
    file(GLOB_RECURSE _nv_jvm_sources CONFIGURE_DEPENDS
      "${NV_HOST_JAVA_SRC}/*.java"
      "${CMAKE_CURRENT_SOURCE_DIR}/tests/jvm/*.java")
    # Platform-free leaf cores exercised by the desktop JVM JNI suites (`nv.linking`, `nv.canvas`, `nv.image`, `nv.media_fit`).
    list(APPEND _nv_jvm_sources
      "${NV_REPO_ROOT}/packages/modules/linking/android/src/main/java/io/github/nativeview/linking/LinkingNative.java"
      "${NV_REPO_ROOT}/packages/modules/canvas/android/src/main/java/io/github/nativeview/modules/canvas/DrawList.java"
      "${NV_REPO_ROOT}/packages/modules/canvas/android/src/main/java/io/github/nativeview/modules/canvas/generated/NvDrawList.java"
      "${NV_REPO_ROOT}/packages/modules/canvas/android/src/main/java/io/github/nativeview/modules/canvas/generated/NvCanvasTables.java"
      "${NV_REPO_ROOT}/packages/modules/media-fit/android/src/main/java/io/github/nativeview/mediafit/generated/NvMediaFitValues.java"
      "${NV_REPO_ROOT}/packages/modules/image/android/src/main/java/io/github/nativeview/modules/image/ImageSource.java"
      "${NV_REPO_ROOT}/packages/modules/image/android/src/main/java/io/github/nativeview/modules/image/NvNativeImageCache.java"
      "${NV_REPO_ROOT}/packages/modules/image/android/src/main/java/io/github/nativeview/modules/image/generated/NvImageCacheAbi.java"
      "${NV_REPO_ROOT}/packages/modules/image/android/src/main/java/io/github/nativeview/modules/image/generated/NvImageCachePolicy.java"
      "${NV_REPO_ROOT}/packages/modules/image/android/src/main/java/io/github/nativeview/modules/image/generated/NvImageTables.java"
      "${NV_REPO_ROOT}/packages/modules/gpu-canvas/android/src/main/java/io/github/nativeview/modules/gpu_canvas/generated/NvGpuCanvasTables.java"
      "${NV_REPO_ROOT}/packages/modules/gpu-canvas/android/src/main/java/io/github/nativeview/modules/gpu_canvas/GpuSurfaceNative.java"
      "${NV_REPO_ROOT}/packages/modules/text-input/android/src/main/java/io/github/nativeview/modules/textinput/generated/NvTextInputTables.java")
    set(NV_JVM_CLASSES "${CMAKE_CURRENT_BINARY_DIR}/jvm-classes")
    add_custom_command(
      OUTPUT "${NV_JVM_CLASSES}/.stamp"
      COMMAND "${CMAKE_COMMAND}" -E rm -rf "${NV_JVM_CLASSES}"
      COMMAND "${Java_JAVAC_EXECUTABLE}" --release 11 -Xlint:all -Werror -d "${NV_JVM_CLASSES}" ${_nv_jvm_sources}
      COMMAND "${CMAKE_COMMAND}" -E touch "${NV_JVM_CLASSES}/.stamp"
      DEPENDS ${_nv_jvm_sources}
      COMMENT "Compiling the JVM JNI suites"
      VERBATIM)
    add_custom_target(nv_jvm_suites ALL DEPENDS "${NV_JVM_CLASSES}/.stamp")

    # `-Xcheck:jni`: the JVM validates every JNI call (pending exceptions, ref kinds, array types)
    # and aborts on misuse, so the suites prove the JNI layer clean, not just its results.
    set(_nv_java -Xcheck:jni -Djava.library.path=$<TARGET_FILE_DIR:nv_android_shell> -cp "${NV_JVM_CLASSES}")
    add_test(NAME android_scene_jni_test
      COMMAND "${Java_JAVA_EXECUTABLE}" ${_nv_java} io.github.nativeview.android.jni.SceneJniTest "${NV_FIXTURES}"
        $<TARGET_FILE:nv_mock_hot_v1> $<TARGET_FILE:nv_mock_hot_v2> $<TARGET_FILE:nv_mock_bad_iface>)
    set(_nv_event_log "${CMAKE_CURRENT_BINARY_DIR}/mock_events.log")
    add_test(NAME android_events_jni_test
      COMMAND "${Java_JAVA_EXECUTABLE}" ${_nv_java} io.github.nativeview.android.jni.EventsJniTest "${NV_FIXTURES}"
        $<TARGET_FILE:nv_mock_showcase> "${_nv_event_log}" $<TARGET_FILE:nv_mock_layout_only>)
    set_tests_properties(android_events_jni_test PROPERTIES ENVIRONMENT "NV_MOCK_EVENT_LOG=${_nv_event_log}")
    add_test(NAME android_pair_jni_test
      COMMAND "${Java_JAVA_EXECUTABLE}" ${_nv_java} io.github.nativeview.android.jni.PairJniTest "${NV_FIXTURES}")
    add_test(NAME android_image_cache_jni_test
      COMMAND "${Java_JAVA_EXECUTABLE}" ${_nv_java} io.github.nativeview.modules.image.ImageCacheJniTest)
    add_test(NAME android_box_shape_jni_test
      COMMAND "${Java_JAVA_EXECUTABLE}" ${_nv_java} io.github.nativeview.android.jni.BoxShapeJniTest)
    add_test(NAME android_zero_cost_jni_test
      COMMAND "${Java_JAVA_EXECUTABLE}" ${_nv_java} io.github.nativeview.android.jni.ZeroCostJniTest
        "${NV_FIXTURES}" $<TARGET_FILE:nv_mock_showcase>)
    add_test(NAME android_transport_jni_test
      COMMAND "${Java_JAVA_EXECUTABLE}" ${_nv_java} io.github.nativeview.android.jni.JniTransportTest)
    set_tests_properties(
      android_transport_jni_test android_scene_jni_test android_events_jni_test android_pair_jni_test android_image_cache_jni_test android_box_shape_jni_test android_zero_cost_jni_test
      PROPERTIES TIMEOUT 60)

    # JDK 22+ FFM transport live suite against `libnv_android_shell` / `libnv_runtime`.
    if(Java_VERSION_MAJOR GREATER_EQUAL 22)
      file(GLOB_RECURSE _nv_ffm_sources CONFIGURE_DEPENDS
        "${NV_REPO_ROOT}/packages/core/host-java/src/main/java22/*.java"
        "${NV_REPO_ROOT}/packages/core/host-java/src/test/java22/*.java")
      if(_nv_ffm_sources)
        set(NV_FFM_CLASSES "${CMAKE_CURRENT_BINARY_DIR}/ffm-classes")
        if(WIN32)
          set(_nv_ffm_cp_sep ";")
        else()
          set(_nv_ffm_cp_sep ":")
        endif()
        add_custom_command(
          OUTPUT "${NV_FFM_CLASSES}/.stamp"
          COMMAND "${CMAKE_COMMAND}" -E rm -rf "${NV_FFM_CLASSES}"
          COMMAND "${Java_JAVAC_EXECUTABLE}" --release 22 -Xlint:all -Werror -cp "${NV_JVM_CLASSES}" -d "${NV_FFM_CLASSES}" ${_nv_ffm_sources}
          COMMAND "${CMAKE_COMMAND}" -E touch "${NV_FFM_CLASSES}/.stamp"
          DEPENDS nv_jvm_suites ${_nv_ffm_sources}
          COMMENT "Compiling the JDK 22+ FFM transport suite"
          VERBATIM)
        add_custom_target(nv_ffm_suite ALL DEPENDS "${NV_FFM_CLASSES}/.stamp")
        add_test(NAME jvm_ffm_nv_transport_test
          COMMAND "${Java_JAVA_EXECUTABLE}" --enable-native-access=ALL-UNNAMED
            -cp "${NV_FFM_CLASSES}${_nv_ffm_cp_sep}${NV_JVM_CLASSES}"
            io.github.nativeview.host.FfmNvTransportTest
            $<TARGET_FILE:nv_android_shell>)
        set_tests_properties(jvm_ffm_nv_transport_test PROPERTIES TIMEOUT 60)
      endif()
    endif()

    # Direct-FFI Kotlin JNI suite against live `libnv_runtime` v8 (`-Xcheck:jni`).
    add_library(nv_mock_direct_ffi MODULE tests/mock_direct_ffi_app.cpp)
    target_include_directories(nv_mock_direct_ffi PRIVATE
      "${NV_REPO_ROOT}/packages/core/host-cxx/include"
      ${NV_ANDROID_DIRECT_JNI_INCLUDES}
    )
    target_compile_options(nv_mock_direct_ffi PRIVATE -Wall -Wextra -Werror -fvisibility=hidden -fvisibility-inlines-hidden)
    add_dependencies(nv_mock_direct_ffi nv_runtime)

    find_program(NV_KOTLINC kotlinc)
    if(NV_KOTLINC)
      file(REAL_PATH "${NV_KOTLINC}" _nv_kotlinc_real)
      get_filename_component(_nv_kotlinc_bin "${_nv_kotlinc_real}" DIRECTORY)
      get_filename_component(_nv_kotlin_home "${_nv_kotlinc_bin}" DIRECTORY)
      find_file(NV_KOTLIN_STDLIB_JAR kotlin-stdlib.jar
        HINTS "${_nv_kotlin_home}/lib" "${_nv_kotlin_home}/libexec/lib"
        NO_DEFAULT_PATH)
      if(NV_KOTLIN_STDLIB_JAR)
        if(WIN32)
          set(_nv_cp_sep ";")
        else()
          set(_nv_cp_sep ":")
        endif()
        set(NV_KOTLINX_COROUTINES_JAR "$ENV{NV_KOTLINX_COROUTINES_JAR}")
        if(NOT EXISTS "${NV_KOTLINX_COROUTINES_JAR}")
          file(GLOB_RECURSE _nv_coro_candidates
            "$ENV{HOME}/.gradle/caches/modules-2/files-2.1/org.jetbrains.kotlinx/kotlinx-coroutines-core-jvm/1.8.1/*/kotlinx-coroutines-core-jvm-1.8.1.jar"
            "$ENV{HOME}/.gradle/caches/modules-2/files-2.1/org.jetbrains.kotlinx/kotlinx-coroutines-core-jvm/*/kotlinx-coroutines-core-jvm-*.jar"
            "$ENV{HOME}/.m2/repository/org/jetbrains/kotlinx/kotlinx-coroutines-core-jvm/*/kotlinx-coroutines-core-jvm-*.jar")
          foreach(_c IN LISTS _nv_coro_candidates)
            if(NOT _c MATCHES "-(sources|javadoc)\\.jar$")
              set(NV_KOTLINX_COROUTINES_JAR "${_c}")
              break()
            endif()
          endforeach()
        endif()
        if(NOT EXISTS "${NV_KOTLINX_COROUTINES_JAR}")
          set(NV_KOTLINX_COROUTINES_JAR "${CMAKE_CURRENT_BINARY_DIR}/deps/kotlinx-coroutines-core-jvm-1.8.1.jar")
          if(NOT EXISTS "${NV_KOTLINX_COROUTINES_JAR}")
            file(DOWNLOAD
              "https://repo1.maven.org/maven2/org/jetbrains/kotlinx/kotlinx-coroutines-core-jvm/1.8.1/kotlinx-coroutines-core-jvm-1.8.1.jar"
              "${NV_KOTLINX_COROUTINES_JAR}"
              STATUS _nv_dl_status)
            list(GET _nv_dl_status 0 _nv_dl_code)
            if(NOT _nv_dl_code EQUAL 0)
              message(FATAL_ERROR "Failed to download kotlinx-coroutines-core-jvm-1.8.1.jar: ${_nv_dl_status}")
            endif()
          endif()
        endif()
        set(_nv_kotlin_direct_sources
          ${NV_ANDROID_DIRECT_KOTLIN_SPECS}
          "${CMAKE_CURRENT_SOURCE_DIR}/tests/jvm/io/github/nativeview/android/jni/DirectFfiJniTest.kt"
          "${CMAKE_CURRENT_SOURCE_DIR}/tests/jvm/io/github/nativeview/android/jni/DirectProviders.kt"
        )
        set(NV_KOTLIN_JAR "${CMAKE_CURRENT_BINARY_DIR}/nv-direct-ffi-jni-test.jar")
        add_custom_command(
          OUTPUT "${NV_KOTLIN_JAR}"
          COMMAND "${NV_KOTLINC}" -jvm-target 11 -cp "${NV_JVM_CLASSES}${_nv_cp_sep}${NV_KOTLINX_COROUTINES_JAR}" ${_nv_kotlin_direct_sources} -d "${NV_KOTLIN_JAR}"
          DEPENDS nv_jvm_suites ${_nv_kotlin_direct_sources}
          COMMENT "Compiling the Kotlin Direct-FFI JNI suite"
          VERBATIM)
        add_custom_target(nv_kotlin_direct_ffi_suite ALL DEPENDS "${NV_KOTLIN_JAR}")
        add_test(NAME android_direct_ffi_jni_test
          COMMAND "${Java_JAVA_EXECUTABLE}" -Xcheck:jni
            -Djava.library.path=$<TARGET_FILE_DIR:nv_android_shell>
            -cp "${NV_KOTLIN_JAR}${_nv_cp_sep}${NV_JVM_CLASSES}${_nv_cp_sep}${NV_KOTLIN_STDLIB_JAR}${_nv_cp_sep}${NV_KOTLINX_COROUTINES_JAR}"
            io.github.nativeview.android.jni.DirectFfiJniTestKt
            $<TARGET_FILE:nv_mock_direct_ffi>)
        set_tests_properties(android_direct_ffi_jni_test PROPERTIES TIMEOUT 60)
      endif()
    endif()
  endif()
endif()
