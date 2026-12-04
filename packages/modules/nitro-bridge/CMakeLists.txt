cmake_minimum_required(VERSION 3.24)
project(nv_nitro_bridge LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

option(NV_WITH_RN_JSI "Enable optional facebook::jsi::NativeState hook in nv_nitro_core.hpp" OFF)

add_library(nv_nitro_bridge STATIC
  src/nv_nitro_c_api.cpp
)

target_include_directories(nv_nitro_bridge
  PUBLIC
    ${CMAKE_CURRENT_SOURCE_DIR}/include
)

find_package(Threads REQUIRED)
target_link_libraries(nv_nitro_bridge PUBLIC Threads::Threads)

if(MSVC)
  target_compile_options(nv_nitro_bridge PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX /DNOMINMAX)
else()
  target_compile_options(nv_nitro_bridge PRIVATE -Wall -Wextra -Werror)
endif()

if(NV_WITH_RN_JSI)
  target_compile_definitions(nv_nitro_bridge PUBLIC NV_WITH_RN_JSI=1)
endif()

if(PROJECT_IS_TOP_LEVEL)
  enable_testing()
  add_executable(nv_nitro_bridge_test tests/nitro_bridge_test.cpp)
  if(MSVC)
    target_compile_options(nv_nitro_bridge_test PRIVATE /Zc:__cplusplus /utf-8 /W4 /WX /DNOMINMAX)
  else()
    target_compile_options(nv_nitro_bridge_test PRIVATE -Wall -Wextra -Werror)
  endif()
  target_link_libraries(nv_nitro_bridge_test PRIVATE nv_nitro_bridge)
  add_test(NAME nitro_bridge_test COMMAND nv_nitro_bridge_test)
endif()
