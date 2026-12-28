cmake_minimum_required(VERSION 3.24)
project(nativeview_network LANGUAGES C CXX)
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

if(APPLE AND CMAKE_GENERATOR MATCHES "Ninja|Xcode")
  enable_language(Swift)
endif()
nv_prepare_swift_provider(network Network [=[AppleNetworkHost { snapshot in
            box.emit { sink in
                NetworkHostRegistration.emitChanged(sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0), snapshot: snapshot)
            }
        }]=])

nv_define_os_module(
  NAME network
  WIN_SOURCES windows/Host.cpp
  WIN_LIBS ole32 uuid iphlpapi ws2_32
  LINUX_SOURCES linux/Host.cpp
  LINUX_GIO_DEFINE NV_HAS_GIO
)
