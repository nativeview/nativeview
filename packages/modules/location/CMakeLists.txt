cmake_minimum_required(VERSION 3.24)
project(nativeview_location LANGUAGES C CXX)
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

if(APPLE AND CMAKE_GENERATOR MATCHES "Ninja|Xcode")
  enable_language(Swift)
endif()
nv_prepare_swift_provider(location Location [=[AppleLocationHost(
            position: { watchId, fix in
                box.emit { sink in
                    LocationHostRegistration.emitPosition(sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0), watchId: watchId, fix: fix)
                }
            },
            authorizationChanged: { status in
                box.emit { sink in
                    LocationHostRegistration.emitAuthorizationChanged(sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0), status: status)
                }
            },
            geofenceEvent: { id, transition, fix in
                box.emit { sink in
                    LocationHostRegistration.emitGeofenceEvent(sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0), id: id, transition: transition, fix: fix)
                }
            }
        )]=])

nv_define_os_module(
  NAME location
  WIN_SOURCES windows/Host.cpp
  WIN_LIBS runtimeobject
  LINUX_SOURCES linux/Host.cpp
  LINUX_GIO_DEFINE NV_HAS_GIO
)
