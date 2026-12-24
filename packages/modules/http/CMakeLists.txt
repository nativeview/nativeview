cmake_minimum_required(VERSION 3.24)
project(nativeview_http LANGUAGES C CXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

if(NOT TARGET nv::host_cxx)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../../core/host-cxx" "${CMAKE_CURRENT_BINARY_DIR}/nv_host_cxx")
endif()

if(NOT WIN32)
  nv_define_cxx_abi_target(NAME http)
  return()
endif()

# `nv_http_win`: the transport behind `HttpEngine::Platform`. The `native` feature of the Rust crate
# compiles the same sources (`build.rs`); this target checks them on their own and with MSVC.
nv_define_os_module(
  NAME http
  WIN_SOURCES windows/certificates.cpp windows/exchange.cpp windows/keys.cpp windows/session.cpp windows/transport.cpp
  WIN_LIBS    winhttp crypt32 ncrypt bcrypt ws2_32
)
target_compile_definitions(nv_http_win PRIVATE _WIN32_WINNT=0x0A00)

if(PROJECT_IS_TOP_LEVEL)
  enable_testing()
  nv_module_warnings(_warnings)
  add_executable(nv_http_win_test windows/tests/transport.cpp)
  set_target_properties(nv_http_win_test PROPERTIES CXX_STANDARD 20 CXX_STANDARD_REQUIRED ON)
  target_compile_options(nv_http_win_test PRIVATE ${_warnings})
  target_link_libraries(nv_http_win_test PRIVATE nv::http_win ws2_32)
  add_test(NAME http_win_transport COMMAND nv_http_win_test)
endif()
