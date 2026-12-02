cmake_minimum_required(VERSION 3.24)
project(nve_os_modules LANGUAGES C CXX)

set(CMAKE_POSITION_INDEPENDENT_CODE ON)

get_filename_component(_nve_repo_root "${CMAKE_CURRENT_SOURCE_DIR}/../.." ABSOLUTE)
include("${_nve_repo_root}/cxx/cmake/NveModuleCxx.cmake")
include("${_nve_repo_root}/cxx/cmake/NveRuntime.cmake")

if(APPLE)
  if(NOT DEFINED CMAKE_OBJC_COMPILER AND CMAKE_C_COMPILER)
    set(CMAKE_OBJC_COMPILER "${CMAKE_C_COMPILER}")
  endif()
  if(NOT DEFINED CMAKE_OBJCXX_COMPILER AND CMAKE_CXX_COMPILER)
    set(CMAKE_OBJCXX_COMPILER "${CMAKE_CXX_COMPILER}")
  endif()
  enable_language(OBJC)
  enable_language(OBJCXX)
endif()

if(NOT TARGET nve_host_cxx)
  add_subdirectory(
    "${_nve_repo_root}/packages/core/host-cxx"
    "${CMAKE_BINARY_DIR}/nve_host_cxx"
  )
endif()

foreach(_mod clipboard filesystem haptics secure-store linking system-env app-scene)
  string(REPLACE "-" "_" _snake "${_mod}")
  if(NOT TARGET nve_${_snake}_cxx)
    add_subdirectory(
      "${_nve_repo_root}/packages/modules/${_mod}"
      "${CMAKE_BINARY_DIR}/nve_os_modules/${_mod}"
    )
  endif()
endforeach()

nve_module_warnings(_nve_os_mod_warnings)

add_library(nve_os_modules SHARED nve_os_modules_c_api.cpp)
add_library(nve::os_modules ALIAS nve_os_modules)
set_target_properties(nve_os_modules PROPERTIES
  CXX_STANDARD 20
  CXX_STANDARD_REQUIRED ON
  CXX_EXTENSIONS OFF
  CXX_VISIBILITY_PRESET hidden
  VISIBILITY_INLINES_HIDDEN ON
)
target_compile_definitions(nve_os_modules PRIVATE NVE_OS_MODULES_BUILDING_LIBRARY=1)
target_compile_options(nve_os_modules PRIVATE ${_nve_os_mod_warnings})
target_include_directories(nve_os_modules PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}/include")
target_link_libraries(nve_os_modules PUBLIC
  nve::clipboard_cxx
  nve::filesystem_cxx
  nve::haptics_cxx
  nve::secure_store_cxx
  nve::linking_cxx
  nve::system_env_cxx
  nve::app_scene_cxx
)

if(APPLE)
  target_link_libraries(nve_os_modules PRIVATE
    nve::clipboard_apple
    nve::filesystem_apple
    nve::haptics_apple
    nve::secure_store_apple
    nve::linking_apple
    nve::system_env_apple
    nve::app_scene_apple
    nve::runtime
  )
  target_link_options(nve_os_modules PRIVATE "-Wl,-exported_symbol,_nve_os_modules_*")
elseif(WIN32)
  target_link_libraries(nve_os_modules PRIVATE
    nve::clipboard_win
    nve::filesystem_win
    nve::secure_store_win
    nve::linking_win
    nve::system_env_win
    nve::runtime
  )
else()
  target_link_libraries(nve_os_modules PRIVATE
    nve::filesystem_linux
    nve::secure_store_linux
    nve::linking_linux
    nve::system_env_linux
    nve::runtime
  )
  target_link_options(nve_os_modules PRIVATE "-Wl,--exclude-libs,ALL")
endif()

if(PROJECT_IS_TOP_LEVEL)
  enable_testing()
  add_executable(nve_os_modules_c_api_test tests/c_api_test.cpp)
  set_target_properties(nve_os_modules_c_api_test PROPERTIES
    CXX_STANDARD 20
    CXX_STANDARD_REQUIRED ON
    CXX_EXTENSIONS OFF
  )
  target_compile_options(nve_os_modules_c_api_test PRIVATE ${_nve_os_mod_warnings})
  target_link_libraries(nve_os_modules_c_api_test PRIVATE nve::os_modules)
  add_test(NAME nve_os_modules_c_api_test COMMAND nve_os_modules_c_api_test)
endif()
