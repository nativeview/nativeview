cmake_minimum_required(VERSION 3.20)
project(nve_widgets_demo_jni LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)

if(NOT NVE_WIDGETS_DEMO_STATICLIB)
  message(FATAL_ERROR "Pass -DNVE_WIDGETS_DEMO_STATICLIB=/path/to/libnve_widgets_demo.a")
endif()

get_filename_component(NVE_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../../../.." ABSOLUTE)
set(NVE_HOST_CXX_INC "${NVE_REPO_ROOT}/packages/core/host-cxx/include")
set(NVE_WIDGETS_INC "${NVE_REPO_ROOT}/packages/modules/widgets/include")
set(NVE_WIDGETS_JNI_DIR "${NVE_REPO_ROOT}/packages/modules/widgets/android/jni")

add_library(nve_widgets_demo SHARED
  DemoWidgetsJni.cpp
  "${NVE_WIDGETS_JNI_DIR}/NveWidgetsJni.cpp"
)

target_include_directories(nve_widgets_demo PRIVATE
  "${NVE_HOST_CXX_INC}"
  "${NVE_WIDGETS_INC}"
)

if(NOT MSVC)
  target_compile_options(nve_widgets_demo PRIVATE -Wall -Wextra -Werror)
endif()

target_link_libraries(nve_widgets_demo PRIVATE
  -Wl,--whole-archive
  "${NVE_WIDGETS_DEMO_STATICLIB}"
  -Wl,--no-whole-archive
  log
  dl
  m
)
