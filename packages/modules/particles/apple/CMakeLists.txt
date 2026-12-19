cmake_minimum_required(VERSION 3.24)
project(nv_particles_apple LANGUAGES C CXX OBJC OBJCXX)

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_apple_view_module(
  NAME particles
  SOURCES
    Sources/NativeViewParticlesAppleCore/core.m
    EmitterView.mm
  PUBLIC_INCLUDES
    Sources/NativeViewParticlesAppleCore/include
  FRAMEWORKS QuartzCore
)
