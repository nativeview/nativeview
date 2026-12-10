cmake_minimum_required(VERSION 3.24)
project(nv_notifications_windows_showcase LANGUAGES C CXX)

if(NOT WIN32)
  message(FATAL_ERROR "The notifications Windows showcase targets Windows (MSVC or MinGW-w64).")
endif()

set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_C_EXTENSIONS OFF)
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

set(NV_HOST_CXX_BUILD_TESTS OFF CACHE BOOL "" FORCE)
add_subdirectory(
  "${CMAKE_CURRENT_SOURCE_DIR}/../../../../core/host-cxx"
  "${CMAKE_CURRENT_BINARY_DIR}/host-cxx"
)

set(_nv_win "${CMAKE_CURRENT_SOURCE_DIR}/../../windows")
add_executable(notifications_windows_showcase
  main.cpp
  "${_nv_win}/core.c"
  "${_nv_win}/balloon.c"
  "${_nv_win}/activation.c"
  "${_nv_win}/toast_args.c"
  "${_nv_win}/toast_ops.c"
  "${_nv_win}/toast_push.c"
  "${_nv_win}/toast_winrt.c"
  "${_nv_win}/toast_xml.c"
  "${_nv_win}/validate.c"
  "${_nv_win}/winrt.c"
  "${_nv_win}/Core.cpp"
)
target_include_directories(notifications_windows_showcase PRIVATE
  "${_nv_win}/include"
  "${CMAKE_CURRENT_SOURCE_DIR}/../../cxx/include"
)
target_compile_definitions(notifications_windows_showcase PRIVATE
  NOMINMAX WIN32_LEAN_AND_MEAN UNICODE _UNICODE
)
target_link_libraries(notifications_windows_showcase PRIVATE
  nv_host_cxx shell32 user32 kernel32 ole32 advapi32
)
if(MSVC)
  target_compile_options(notifications_windows_showcase PRIVATE
    /W4 /WX /utf-8 $<$<COMPILE_LANGUAGE:CXX>:/Zc:__cplusplus /permissive- /EHsc>)
else()
  target_compile_options(notifications_windows_showcase PRIVATE -Wall -Wextra -Werror)
endif()

enable_testing()
add_test(NAME notifications_windows_self_test COMMAND notifications_windows_showcase --self-test)
