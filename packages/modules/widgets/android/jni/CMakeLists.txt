cmake_minimum_required(VERSION 3.20)
project(nv_widgets_jni LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)

get_filename_component(NV_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../../.." ABSOLUTE)
set(NV_HOST_CXX_INC "${NV_REPO_ROOT}/packages/core/host-cxx/include")
set(NV_WIDGETS_INC "${NV_REPO_ROOT}/packages/modules/widgets/include")
set(NV_WIDGETS_GEN_INC "${NV_REPO_ROOT}/packages/modules/widgets/cxx/include")
set(NV_HOST_JAVA_SRC "${NV_REPO_ROOT}/packages/core/host-java/src/main/java")
set(NV_WIDGETS_JAVA_SRC "${CMAKE_CURRENT_SOURCE_DIR}/../src/main/java")

# Object library consumers (Android NDK / app shared libraries) link alongside the Rust widget provider.
add_library(nv_widgets_jni OBJECT Core.cpp)
target_include_directories(nv_widgets_jni PUBLIC
  "${NV_HOST_CXX_INC}"
  "${NV_WIDGETS_INC}"
  "${NV_WIDGETS_GEN_INC}"
)
if(NOT MSVC)
  target_compile_options(nv_widgets_jni PRIVATE -Wall -Wextra -Werror)
endif()

# Direct-FFI host registration (`WidgetsHost` 0x001D) linked into Android apps alongside `libnv_runtime`.
add_library(nv_widgets_host_jni OBJECT Host.cpp)
target_include_directories(nv_widgets_host_jni PUBLIC
  "${NV_HOST_CXX_INC}"
  "${NV_WIDGETS_INC}"
  "${NV_WIDGETS_GEN_INC}"
)
if(NOT MSVC)
  target_compile_options(nv_widgets_host_jni PRIVATE -Wall -Wextra -Werror)
endif()

if(ANDROID)
  # Bundle both the widget provider JNI bridge (`Core.cpp`) and the Direct-FFI host bridge
  # (`Host.cpp`) into `libnv_widgets_jni.so` inside `nativeview-widgets-android`'s AAR.
  # Symbols supplied by the consumer app's Rust widget provider (`nv_widget_*`) and
  # `libnv_android_shell.so` (`nv_runtime_*`) resolve dynamically at runtime.
  add_library(nv_widgets_jni_shared SHARED
    $<TARGET_OBJECTS:nv_widgets_jni>
    $<TARGET_OBJECTS:nv_widgets_host_jni>
  )
  set_target_properties(nv_widgets_jni_shared PROPERTIES OUTPUT_NAME "nv_widgets_jni")
  target_link_options(nv_widgets_jni_shared PRIVATE "-Wl,--unresolved-symbols=ignore-all")
endif()

if(NOT ANDROID)
  find_package(JNI REQUIRED)
  target_include_directories(nv_widgets_jni PRIVATE ${JNI_INCLUDE_DIRS})
  target_include_directories(nv_widgets_host_jni PRIVATE ${JNI_INCLUDE_DIRS})

  include(CTest)
  if(BUILD_TESTING)
    find_package(Java 11 REQUIRED COMPONENTS Runtime Development)

    # Live shared JNI library linking Core.cpp and Host.cpp against a strict C++20 mock of
    # `nv/widgets/scene.h` and `NvRuntimeApi` host registration.
    add_library(nv_widgets_jni_test SHARED
      $<TARGET_OBJECTS:nv_widgets_jni>
      $<TARGET_OBJECTS:nv_widgets_host_jni>
      tests/mock_widgets_provider.cpp
      tests/mock_widgets_host.cpp
    )
    target_include_directories(nv_widgets_jni_test PRIVATE
      "${NV_HOST_CXX_INC}"
      "${NV_WIDGETS_INC}"
      "${NV_WIDGETS_GEN_INC}"
      ${JNI_INCLUDE_DIRS}
    )
    if(NOT MSVC)
      target_compile_options(nv_widgets_jni_test PRIVATE -Wall -Wextra -Werror)
    endif()

    file(GLOB_RECURSE _nv_host_java_sources CONFIGURE_DEPENDS "${NV_HOST_JAVA_SRC}/*.java")
    set(_nv_widgets_jvm_sources
      ${_nv_host_java_sources}
      "${NV_WIDGETS_JAVA_SRC}/io/github/nativeview/modules/widgets/generated/NvWidgetsTables.java"
      "${NV_WIDGETS_JAVA_SRC}/io/github/nativeview/modules/widgets/LiveUpdateTypes.java"
      "${NV_WIDGETS_JAVA_SRC}/io/github/nativeview/modules/widgets/WidgetTypes.java"
      "${NV_WIDGETS_JAVA_SRC}/io/github/nativeview/modules/widgets/WidgetWireCodec.java"
      "${NV_WIDGETS_JAVA_SRC}/io/github/nativeview/modules/widgets/NvWidgetsNativeBridge.java"
      "${CMAKE_CURRENT_SOURCE_DIR}/tests/jvm/io/github/nativeview/modules/widgets/NvWidgetsHost.java"
      "${CMAKE_CURRENT_SOURCE_DIR}/tests/jvm/io/github/nativeview/modules/widgets/jni/WidgetsJniTest.java"
    )
    set(NV_WIDGETS_JVM_CLASSES "${CMAKE_CURRENT_BINARY_DIR}/jvm-classes")
    add_custom_command(
      OUTPUT "${NV_WIDGETS_JVM_CLASSES}/.stamp"
      COMMAND "${CMAKE_COMMAND}" -E rm -rf "${NV_WIDGETS_JVM_CLASSES}"
      COMMAND "${Java_JAVAC_EXECUTABLE}" --release 11 -Xlint:all -Werror -d "${NV_WIDGETS_JVM_CLASSES}" ${_nv_widgets_jvm_sources}
      COMMAND "${CMAKE_COMMAND}" -E touch "${NV_WIDGETS_JVM_CLASSES}/.stamp"
      DEPENDS ${_nv_widgets_jvm_sources}
      COMMENT "Compiling Widgets JNI CheckJNI test classes"
      VERBATIM
    )
    add_custom_target(nv_widgets_jvm_test_classes ALL DEPENDS "${NV_WIDGETS_JVM_CLASSES}/.stamp")

    add_test(
      NAME widgets_jni_check_test
      COMMAND "${Java_JAVA_EXECUTABLE}"
        -Xcheck:jni
        "-Djava.library.path=$<TARGET_FILE_DIR:nv_widgets_jni_test>"
        -cp "${NV_WIDGETS_JVM_CLASSES}"
        io.github.nativeview.modules.widgets.jni.WidgetsJniTest
    )
    set_tests_properties(widgets_jni_check_test PROPERTIES TIMEOUT 60)
  endif()
endif()
