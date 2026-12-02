cmake_minimum_required(VERSION 3.20)
project(nv_widgets_demo_windows LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

if(NOT NV_WIDGETS_DEMO_STATICLIB)
  message(FATAL_ERROR "Pass -DNV_WIDGETS_DEMO_STATICLIB=/path/to/libnativeview_widgets_demo.(a|lib)")
endif()

get_filename_component(NV_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../../.." ABSOLUTE)
set(NV_WIDGETS_WINDOWS_BUILD_TESTS OFF CACHE BOOL "" FORCE)
add_subdirectory("${NV_REPO_ROOT}/packages/modules/widgets/windows" "${CMAKE_CURRENT_BINARY_DIR}/nv_widgets_windows")

if(WIN32)
  # Use the Windows GUI subsystem so Windows 11 Widgets Board COM activation
  # (`-RegisterProcessAsComServer`) never pops open a console window, while
  # keeping standard `main(int, char**)` for `--preview`.
  add_executable(nv_widgets_demo_windows WIN32 main.cpp)
else()
  add_executable(nv_widgets_demo_windows main.cpp)
endif()
target_link_libraries(nv_widgets_demo_windows PRIVATE
  nv::widgets_windows
  "${NV_WIDGETS_DEMO_STATICLIB}"
)

if(MSVC)
  target_compile_options(nv_widgets_demo_windows PRIVATE /W4 /WX /utf-8 /Zc:__cplusplus /permissive- /EHsc /bigobj)
  target_link_options(nv_widgets_demo_windows PRIVATE /ENTRY:mainCRTStartup)
  target_link_libraries(nv_widgets_demo_windows PRIVATE
    ws2_32 userenv ntdll bcrypt advapi32 ole32 oleaut32 runtimeobject synchronization
  )
else()
  target_compile_options(nv_widgets_demo_windows PRIVATE -Wall -Wextra -Werror -pedantic)
  if(APPLE)
    target_link_libraries(nv_widgets_demo_windows PRIVATE "-framework Security" "-framework Foundation")
  elseif(UNIX)
    target_link_libraries(nv_widgets_demo_windows PRIVATE dl pthread m)
  endif()
endif()
