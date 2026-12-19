cmake_minimum_required(VERSION 3.24)
project(nv_host_napi LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)

get_filename_component(_nv_repo_root "${CMAKE_CURRENT_SOURCE_DIR}/../../../.." ABSOLUTE)

if(NOT DEFINED NV_NODE_INCLUDE_DIR OR "${NV_NODE_INCLUDE_DIR}" STREQUAL "")
  find_program(_nv_node_exe NAMES node)
  if(_nv_node_exe)
    execute_process(
      COMMAND "${_nv_node_exe}" -p "require('path').resolve(require('path').dirname(process.execPath), '..', 'include', 'node')"
      OUTPUT_VARIABLE NV_NODE_INCLUDE_DIR
      OUTPUT_STRIP_TRAILING_WHITESPACE
    )
  endif()
endif()

if(NOT EXISTS "${NV_NODE_INCLUDE_DIR}/node_api.h")
  message(FATAL_ERROR "node_api.h not found in '${NV_NODE_INCLUDE_DIR}'. Set -DNV_NODE_INCLUDE_DIR=<path>.")
endif()

add_library(nv_host_napi SHARED addon.cpp modules.cpp session.cpp)
set_target_properties(nv_host_napi PROPERTIES
  PREFIX ""
  SUFFIX ".node"
  OUTPUT_NAME "nv_host_napi"
)

target_compile_definitions(nv_host_napi PRIVATE NAPI_VERSION=8)
target_include_directories(nv_host_napi PRIVATE
  "${CMAKE_CURRENT_SOURCE_DIR}"
  "${NV_NODE_INCLUDE_DIR}"
  "${_nv_repo_root}/packages/core/host-cxx/include"
)

if(MSVC)
  target_compile_options(nv_host_napi PRIVATE /W4 /WX /O2)
else()
  target_compile_options(nv_host_napi PRIVATE -Wall -Wextra -Werror -O2)
endif()

if(APPLE)
  target_link_options(nv_host_napi PRIVATE "-Wl,-undefined,dynamic_lookup")
elseif(UNIX)
  target_link_libraries(nv_host_napi PRIVATE dl pthread)
endif()
