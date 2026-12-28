cmake_minimum_required(VERSION 3.24)
project(nativeview_biometrics LANGUAGES C CXX)
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

if(APPLE AND CMAKE_GENERATOR MATCHES "Ninja|Xcode")
  enable_language(Swift)
endif()
nv_prepare_swift_provider(biometrics Biometrics [=[AppleBiometricsHost(resolveAnchor: {
            #if os(iOS)
            UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first
            #else
            NSApplication.shared.keyWindow
            #endif
        })]=])

nv_define_os_module(
  NAME biometrics
  WIN_SOURCES windows/Host.cpp
  WIN_LIBS shell32 runtimeobject
  LINUX_SOURCES linux/Host.cpp
  LINUX_GIO_DEFINE NV_HAS_GIO
)
