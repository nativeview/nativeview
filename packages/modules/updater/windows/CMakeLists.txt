cmake_minimum_required(VERSION 3.24)
if(NOT TARGET nv::updater_win)
  add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/.." "${CMAKE_CURRENT_BINARY_DIR}/nv_updater_root")
endif()
