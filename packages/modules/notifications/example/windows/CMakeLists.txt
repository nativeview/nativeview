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

# The module's own `nv::notifications_win` target (`../../CMakeLists.txt`) carries the C core,
# `Core.cpp`, its include directories, and its Win32 libraries.
add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../.." "${CMAKE_CURRENT_BINARY_DIR}/notifications")

add_executable(notifications_windows_showcase main.cpp)
target_compile_definitions(notifications_windows_showcase PRIVATE
  NOMINMAX WIN32_LEAN_AND_MEAN UNICODE _UNICODE
)
target_link_libraries(notifications_windows_showcase PRIVATE nv::notifications_win)
if(MSVC)
  target_compile_options(notifications_windows_showcase PRIVATE
    /W4 /WX /utf-8 $<$<COMPILE_LANGUAGE:CXX>:/Zc:__cplusplus /permissive- /EHsc>)
else()
  target_compile_options(notifications_windows_showcase PRIVATE -Wall -Wextra -Werror)
endif()

enable_testing()
add_test(NAME notifications_windows_self_test COMMAND notifications_windows_showcase --self-test)
