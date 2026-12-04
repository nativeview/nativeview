cmake_minimum_required(VERSION 3.20)
project(nv_widgets_demo_jni LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)

if(NOT NV_WIDGETS_DEMO_STATICLIB)
  message(FATAL_ERROR "Pass -DNV_WIDGETS_DEMO_STATICLIB=/path/to/libnativeview_widgets_demo.a")
endif()

get_filename_component(NV_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../../../.." ABSOLUTE)
set(NV_HOST_CXX_INC "${NV_REPO_ROOT}/packages/core/host-cxx/include")
set(NV_WIDGETS_INC "${NV_REPO_ROOT}/packages/modules/widgets/include")
set(NV_WIDGETS_JNI_DIR "${NV_REPO_ROOT}/packages/modules/widgets/android/jni")

add_library(nativeview_widgets_demo SHARED
  DemoWidgetsJni.cpp
  "${NV_WIDGETS_JNI_DIR}/NvWidgetsJni.cpp"
)

target_include_directories(nativeview_widgets_demo PRIVATE
  "${NV_HOST_CXX_INC}"
  "${NV_WIDGETS_INC}"
)

if(NOT MSVC)
  target_compile_options(nativeview_widgets_demo PRIVATE -Wall -Wextra -Werror)
endif()

target_link_libraries(nativeview_widgets_demo PRIVATE
  -Wl,--whole-archive
  "${NV_WIDGETS_DEMO_STATICLIB}"
  -Wl,--no-whole-archive
  log
  dl
  m
)
