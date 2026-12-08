cmake_minimum_required(VERSION 3.24)
project(nv_video_qt LANGUAGES C CXX)

if(NOT TARGET nv_video_qt)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_qt6()

  if(NOT TARGET nv::video_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_video_cxx")
  endif()

  find_package(Qt6 COMPONENTS Multimedia MultimediaWidgets QUIET)

  nv_define_desktop_component_module(
    TARGET nv_video_qt ALIAS nv::video_qt TOOLKIT QT
    SOURCES Host.cpp Component.cpp LIBS nv::video_cxx Qt6::Widgets
  )
  set_target_properties(nv_video_qt PROPERTIES AUTOMOC OFF)
  if(TARGET Qt6::Multimedia AND TARGET Qt6::MultimediaWidgets)
    target_compile_definitions(nv_video_qt PUBLIC NV_HAS_QT_MULTIMEDIA=1)
    target_link_libraries(nv_video_qt PRIVATE Qt6::Multimedia Qt6::MultimediaWidgets)
  else()
    target_compile_definitions(nv_video_qt PUBLIC NV_HAS_QT_MULTIMEDIA=0)
  endif()
endif()
