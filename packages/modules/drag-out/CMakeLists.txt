cmake_minimum_required(VERSION 3.24)
project(nativeview_drag_out LANGUAGES C CXX)
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

if(APPLE AND CMAKE_GENERATOR MATCHES "Ninja|Xcode")
  enable_language(Swift)
endif()
nv_prepare_swift_provider(drag_out DragOut [=[AppleDragOutHost(sessionChanged: { event in
            box.emit { sink in
                DragOutHostRegistration.emitSessionChanged(sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0), event: event)
            }
        })]=])

nv_define_os_module(
  NAME drag_out
  WIN_SOURCES windows/Host.cpp
  WIN_LIBS ole32 shell32 gdi32 user32 uuid
  LINUX_SOURCES linux/Host.cpp
  GTK_SOURCES gtk/Host.cpp
  QT_SOURCES qt/Host.cpp
)

if(PROJECT_IS_TOP_LEVEL)
  enable_testing()
  nv_add_module_test(nv_drag_out_cxx_test
    SOURCES cxx/tests/host_test.cpp
    LIBS nv::drag_out_cxx
  )
endif()
