cmake_minimum_required(VERSION 3.24)
project(nativeview_permissions LANGUAGES C CXX)
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

if(APPLE AND CMAKE_GENERATOR MATCHES "Ninja|Xcode")
  enable_language(Swift)
endif()
nv_prepare_swift_provider(permissions Permissions [=[ApplePermissionsHost { permission, state in
            box.emit { sink in
                PermissionsHostRegistration.emitChanged(sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0), permission: permission, state: state)
            }
        }]=])

nv_define_os_module(
  NAME permissions
  WIN_SOURCES windows/Host.cpp
  WIN_LIBS shell32 runtimeobject
  LINUX_SOURCES linux/Host.cpp
  LINUX_GIO_DEFINE NV_HAS_GIO
)
