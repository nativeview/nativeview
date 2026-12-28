cmake_minimum_required(VERSION 3.24)
project(nativeview_audio LANGUAGES C CXX)
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

if(APPLE AND CMAKE_GENERATOR MATCHES "Ninja|Xcode")
  enable_language(Swift)
endif()
nv_prepare_swift_provider(audio Audio [=[AppleAudioHost(
            onRemote: { ev in box.emit { AudioHostRegistration.emitRemoteCommand(sink: $0, target: NvSurfaceToken(surface_id: 0, reload_gen: 0), event: ev) } },
            onMeter: { r in box.emit { AudioHostRegistration.emitCaptureMeter(sink: $0, target: NvSurfaceToken(surface_id: 0, reload_gen: 0), reading: r) } },
            onSpeech: { r in box.emit { AudioHostRegistration.emitSpeechResult(sink: $0, target: NvSurfaceToken(surface_id: 0, reload_gen: 0), result: r) } }
        )]=])

nv_define_os_module(
  NAME audio
  WIN_SOURCES windows/Host.cpp
  WIN_LIBS ole32 uuid avrt
  LINUX_SOURCES linux/Host.cpp
)
if(UNIX AND NOT APPLE AND TARGET nv_audio_linux)
  target_link_libraries(nv_audio_linux PRIVATE ${CMAKE_DL_LIBS})
endif()
