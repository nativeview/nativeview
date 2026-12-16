cmake_minimum_required(VERSION 3.24)
project(nativeview_ai LANGUAGES C CXX)

add_library(nv_ai_cxx INTERFACE)
add_library(nv::ai_cxx ALIAS nv_ai_cxx)

target_include_directories(nv_ai_cxx INTERFACE
  "${CMAKE_CURRENT_SOURCE_DIR}/cxx/include"
)

target_compile_features(nv_ai_cxx INTERFACE cxx_std_20)
