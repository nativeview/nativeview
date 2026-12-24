cmake_minimum_required(VERSION 3.24)
project(nv_os_modules LANGUAGES C CXX)

include(GNUInstallDirs)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)

get_filename_component(_nv_repo_root "${CMAKE_CURRENT_SOURCE_DIR}/../.." ABSOLUTE)
include("${_nv_repo_root}/cxx/cmake/NvModuleCxx.cmake")
include("${_nv_repo_root}/cxx/cmake/NvRuntime.cmake")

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

if(NOT TARGET nv_host_cxx)
  add_subdirectory(
    "${_nv_repo_root}/packages/core/host-cxx"
    "${CMAKE_BINARY_DIR}/nv_host_cxx"
  )
endif()

foreach(_mod clipboard filesystem haptics secure-store linking system-env app-scene)
  string(REPLACE "-" "_" _snake "${_mod}")
  if(NOT TARGET nv_${_snake}_cxx)
    add_subdirectory(
      "${_nv_repo_root}/packages/modules/${_mod}"
      "${CMAKE_BINARY_DIR}/nv_os_modules/${_mod}"
    )
  endif()
endforeach()

nv_module_warnings(_nv_os_mod_warnings)

add_library(nv_os_modules SHARED c_api.cpp)
add_library(nv::os_modules ALIAS nv_os_modules)
add_library(nativeview::os_modules ALIAS nv_os_modules)
set_target_properties(nv_os_modules PROPERTIES
  EXPORT_NAME os_modules
  CXX_STANDARD 20
  CXX_STANDARD_REQUIRED ON
  CXX_EXTENSIONS OFF
  CXX_VISIBILITY_PRESET hidden
  VISIBILITY_INLINES_HIDDEN ON
)
target_compile_definitions(nv_os_modules PRIVATE NV_OS_MODULES_BUILDING_LIBRARY=1)
target_compile_options(nv_os_modules PRIVATE ${_nv_os_mod_warnings})
target_include_directories(nv_os_modules PUBLIC
  $<BUILD_INTERFACE:${CMAKE_CURRENT_SOURCE_DIR}/include>
  $<INSTALL_INTERFACE:${CMAKE_INSTALL_INCLUDEDIR}>
)
target_link_libraries(nv_os_modules PUBLIC
  nv::clipboard_cxx
  nv::filesystem_cxx
  nv::haptics_cxx
  nv::secure_store_cxx
  nv::linking_cxx
  nv::system_env_cxx
  nv::app_scene_cxx
)

if(APPLE)
  target_link_libraries(nv_os_modules PRIVATE
    nv::clipboard_apple
    nv::filesystem_apple
    nv::haptics_apple
    nv::secure_store_apple
    nv::linking_apple
    nv::system_env_apple
    nv::app_scene_apple
    nv::runtime
  )
  target_link_options(nv_os_modules PRIVATE "-Wl,-exported_symbol,_nv_os_modules_*")
elseif(WIN32)
  target_link_libraries(nv_os_modules PRIVATE
    nv::clipboard_win
    nv::filesystem_win
    nv::secure_store_win
    nv::linking_win
    nv::system_env_win
    nv::runtime
  )
else()
  target_link_libraries(nv_os_modules PRIVATE
    nv::filesystem_linux
    nv::secure_store_linux
    nv::linking_linux
    nv::system_env_linux
    nv::runtime
  )
  target_link_options(nv_os_modules PRIVATE "-Wl,--exclude-libs,ALL")
endif()

if(PROJECT_IS_TOP_LEVEL)
  enable_testing()
  add_executable(nv_os_modules_c_api_test tests/c_api.cpp)
  set_target_properties(nv_os_modules_c_api_test PROPERTIES
    CXX_STANDARD 20
    CXX_STANDARD_REQUIRED ON
    CXX_EXTENSIONS OFF
  )
  target_compile_options(nv_os_modules_c_api_test PRIVATE ${_nv_os_mod_warnings})
  target_link_libraries(nv_os_modules_c_api_test PRIVATE nv::os_modules)
  add_test(NAME nv_os_modules_c_api_test COMMAND nv_os_modules_c_api_test)

  # An app that only links a module's leaf gets its provider without registering it.
  if(APPLE)
    set(_leaf apple)
  elseif(WIN32)
    set(_leaf win)
  else()
    set(_leaf linux)
  endif()
  foreach(_test
    "clipboard:packages/modules/clipboard/cxx/tests/auto_register.cpp"
    "system_env:packages/modules/system-env/cxx/tests/auto_register.cpp"
  )
    string(REPLACE ":" ";" _test "${_test}")
    list(GET _test 0 _mod)
    list(GET _test 1 _source)
    if(TARGET nv::${_mod}_${_leaf})
      nv_add_module_test(nv_${_mod}_auto_register_test
        SOURCES "${_nv_repo_root}/${_source}"
        LIBS nv::${_mod}_cxx nv::${_mod}_${_leaf} nv::runtime)
    endif()
  endforeach()
endif()
