cmake_minimum_required(VERSION 3.24)
project(nativeview_app_lifecycle LANGUAGES C CXX)
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

if(APPLE AND CMAKE_GENERATOR MATCHES "Ninja|Xcode")
  enable_language(Swift)
endif()
nv_prepare_swift_provider(app_lifecycle AppLifecycle [=[AppleAppLifecycleHost(
        stateChanged: { snapshot in
            box.emit { sink in
                AppLifecycleHostRegistration.emitStateChanged(sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0), snapshot: snapshot)
            }
        },
        pageTransition: { transition in
            box.emit { sink in
                AppLifecycleHostRegistration.emitPageTransition(sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0), transition: transition)
            }
        },
        backgroundTask: { event in
            box.emit { sink in
                AppLifecycleHostRegistration.emitBackgroundTask(sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0), event: event)
            }
        }
    )]=])

nv_define_os_module(
  NAME app_lifecycle
  WIN_SOURCES windows/Host.cpp
  WIN_LIBS user32 wtsapi32
  LINUX_SOURCES linux/Host.cpp
  LINUX_GIO_DEFINE NV_HAS_GIO
)

if(PROJECT_IS_TOP_LEVEL)
  enable_testing()
  nv_add_module_test(nv_app_lifecycle_cxx_test
    SOURCES cxx/tests/host_test.cpp
    LIBS nv::app_lifecycle_cxx
  )
endif()
