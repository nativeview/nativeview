cmake_minimum_required(VERSION 3.24)
project(nativeview_sensors LANGUAGES C CXX)
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

if(APPLE AND CMAKE_GENERATOR MATCHES "Ninja|Xcode")
  enable_language(Swift)
endif()
nv_prepare_swift_provider(sensors Sensors [=[AppleSensorsHost(
            vec3: { subId, kind, sample in
                box.emit { sink in
                    SensorsHostRegistration.emitVec3(sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0), subscriptionId: subId, kind: kind, sample: sample)
                }
            },
            attitude: { subId, sample in
                box.emit { sink in
                    SensorsHostRegistration.emitAttitude(sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0), subscriptionId: subId, sample: sample)
                }
            },
            pedometer: { subId, sample in
                box.emit { sink in
                    SensorsHostRegistration.emitPedometer(sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0), subscriptionId: subId, sample: sample)
                }
            }
        )]=])

nv_define_os_module(
  NAME sensors
  WIN_SOURCES windows/Host.cpp
  WIN_LIBS runtimeobject
  LINUX_SOURCES linux/Host.cpp
  LINUX_GIO_DEFINE NV_HAS_GIO
)
