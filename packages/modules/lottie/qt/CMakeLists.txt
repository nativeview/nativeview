cmake_minimum_required(VERSION 3.24)
project(nv_lottie_qt LANGUAGES C CXX)

if(NOT TARGET nv_lottie_qt)
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvHostStack.cmake")
  include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvDesktopToolkits.cmake")
  nv_find_qt6()

  if(NOT TARGET nv::lottie_cxx)
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cxx" "${CMAKE_BINARY_DIR}/nv_lottie_cxx")
  endif()

  nv_define_desktop_component_module(
    TARGET nv_lottie_qt ALIAS nv::lottie_qt TOOLKIT QT
    SOURCES LottieWidget.cpp PaintComponent.cpp LIBS nv::lottie_cxx Qt6::Widgets
  )
endif()
