cmake_minimum_required(VERSION 3.20)
project(nve_widgets_jni LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)

get_filename_component(NVE_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../../.." ABSOLUTE)
set(NVE_HOST_CXX_INC "${NVE_REPO_ROOT}/packages/core/host-cxx/include")
set(NVE_WIDGETS_INC "${NVE_REPO_ROOT}/packages/modules/widgets/include")
set(NVE_WIDGETS_GEN_INC "${NVE_REPO_ROOT}/packages/modules/widgets/cxx/include")
set(NVE_HOST_JAVA_SRC "${NVE_REPO_ROOT}/packages/core/host-java/src/main/java")
set(NVE_WIDGETS_JAVA_SRC "${CMAKE_CURRENT_SOURCE_DIR}/../src/main/java")

# Object library consumers (Android NDK / app shared libraries) link alongside the Rust widget provider.
add_library(nve_widgets_jni OBJECT NveWidgetsJni.cpp)
target_include_directories(nve_widgets_jni PUBLIC
  "${NVE_HOST_CXX_INC}"
  "${NVE_WIDGETS_INC}"
  "${NVE_WIDGETS_GEN_INC}"
)
if(NOT MSVC)
  target_compile_options(nve_widgets_jni PRIVATE -Wall -Wextra -Werror)
endif()

# Direct-FFI host registration (`WidgetsHost` 0x001D) linked into Android apps alongside `libnve_runtime`.
add_library(nve_widgets_host_jni OBJECT NveWidgetsHostJni.cpp)
target_include_directories(nve_widgets_host_jni PUBLIC
  "${NVE_HOST_CXX_INC}"
  "${NVE_WIDGETS_INC}"
  "${NVE_WIDGETS_GEN_INC}"
)
if(NOT MSVC)
  target_compile_options(nve_widgets_host_jni PRIVATE -Wall -Wextra -Werror)
endif()

if(NOT ANDROID)
  find_package(JNI REQUIRED)
  target_include_directories(nve_widgets_jni PRIVATE ${JNI_INCLUDE_DIRS})
  target_include_directories(nve_widgets_host_jni PRIVATE ${JNI_INCLUDE_DIRS})

  include(CTest)
  if(BUILD_TESTING)
    find_package(Java 11 REQUIRED COMPONENTS Runtime Development)

    # Live shared JNI library linking NveWidgetsJni.cpp against a strict C++20 mock of `nve_widgets_scene.h`.
    add_library(nve_widgets_jni_test SHARED
      $<TARGET_OBJECTS:nve_widgets_jni>
      tests/mock_widgets_provider.cpp
    )
    target_include_directories(nve_widgets_jni_test PRIVATE
      "${NVE_HOST_CXX_INC}"
      "${NVE_WIDGETS_INC}"
      "${NVE_WIDGETS_GEN_INC}"
      ${JNI_INCLUDE_DIRS}
    )
    if(NOT MSVC)
      target_compile_options(nve_widgets_jni_test PRIVATE -Wall -Wextra -Werror)
    endif()

    file(GLOB_RECURSE _nve_host_java_sources CONFIGURE_DEPENDS "${NVE_HOST_JAVA_SRC}/*.java")
    set(_nve_widgets_jvm_sources
      ${_nve_host_java_sources}
      "${NVE_WIDGETS_JAVA_SRC}/dev/nve/modules/widgets/generated/NveWidgetsTables.java"
      "${NVE_WIDGETS_JAVA_SRC}/dev/nve/modules/widgets/WidgetTypes.java"
      "${NVE_WIDGETS_JAVA_SRC}/dev/nve/modules/widgets/WidgetWireCodec.java"
      "${NVE_WIDGETS_JAVA_SRC}/dev/nve/modules/widgets/NveWidgetsNativeBridge.java"
      "${CMAKE_CURRENT_SOURCE_DIR}/tests/jvm/dev/nve/modules/widgets/jni/WidgetsJniTest.java"
    )
    set(NVE_WIDGETS_JVM_CLASSES "${CMAKE_CURRENT_BINARY_DIR}/jvm-classes")
    add_custom_command(
      OUTPUT "${NVE_WIDGETS_JVM_CLASSES}/.stamp"
      COMMAND "${CMAKE_COMMAND}" -E rm -rf "${NVE_WIDGETS_JVM_CLASSES}"
      COMMAND "${Java_JAVAC_EXECUTABLE}" --release 11 -Xlint:all -Werror -d "${NVE_WIDGETS_JVM_CLASSES}" ${_nve_widgets_jvm_sources}
      COMMAND "${CMAKE_COMMAND}" -E touch "${NVE_WIDGETS_JVM_CLASSES}/.stamp"
      DEPENDS ${_nve_widgets_jvm_sources}
      COMMENT "Compiling Widgets JNI CheckJNI test classes"
      VERBATIM
    )
    add_custom_target(nve_widgets_jvm_test_classes ALL DEPENDS "${NVE_WIDGETS_JVM_CLASSES}/.stamp")

    add_test(
      NAME widgets_jni_check_test
      COMMAND "${Java_JAVA_EXECUTABLE}"
        -Xcheck:jni
        "-Djava.library.path=$<TARGET_FILE_DIR:nve_widgets_jni_test>"
        -cp "${NVE_WIDGETS_JVM_CLASSES}"
        dev.nve.modules.widgets.jni.WidgetsJniTest
    )
    set_tests_properties(widgets_jni_check_test PROPERTIES TIMEOUT 60)
  endif()
endif()
