cmake_minimum_required(VERSION 3.20)
project(nve_widgets_demo_windows LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

if(NOT NVE_WIDGETS_DEMO_STATICLIB)
  message(FATAL_ERROR "Pass -DNVE_WIDGETS_DEMO_STATICLIB=/path/to/libnve_widgets_demo.(a|lib)")
endif()

get_filename_component(NVE_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../../.." ABSOLUTE)
set(NVE_WIDGETS_WINDOWS_BUILD_TESTS OFF CACHE BOOL "" FORCE)
add_subdirectory("${NVE_REPO_ROOT}/packages/modules/widgets/windows" "${CMAKE_CURRENT_BINARY_DIR}/nve_widgets_windows")

add_executable(nve_widgets_demo_windows main.cpp)
target_link_libraries(nve_widgets_demo_windows PRIVATE
  nve::widgets_windows
  "${NVE_WIDGETS_DEMO_STATICLIB}"
)

if(MSVC)
  target_compile_options(nve_widgets_demo_windows PRIVATE /W4 /WX /utf-8 /Zc:__cplusplus /permissive- /EHsc)
  target_link_libraries(nve_widgets_demo_windows PRIVATE
    ws2_32 userenv ntdll bcrypt advapi32 ole32 oleaut32 runtimeobject synchronization
  )
else()
  target_compile_options(nve_widgets_demo_windows PRIVATE -Wall -Wextra -Werror -pedantic)
  if(APPLE)
    target_link_libraries(nve_widgets_demo_windows PRIVATE "-framework Security" "-framework Foundation")
  elseif(UNIX)
    target_link_libraries(nve_widgets_demo_windows PRIVATE dl pthread m)
  endif()
endif()
