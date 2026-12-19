cmake_minimum_required(VERSION 3.24)
project(nativeview_notifications LANGUAGES C CXX)
if(APPLE)
  enable_language(OBJC OBJCXX)
endif()

include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

nv_define_os_module(
  NAME notifications
  AUTOREGISTER
  WIN_SOURCES   windows/core.c windows/balloon.c windows/activation.c windows/push_payload.c
                windows/toast_args.c windows/toast_ops.c windows/toast_push.c windows/toast_winrt.c
                windows/toast_xml.c windows/validate.c windows/winrt.c windows/Core.cpp
  WIN_LIBS      shell32 user32 kernel32 ole32 advapi32
  LINUX_SOURCES linux/core.c linux/deliver.c linux/freedesktop.c linux/portal.c linux/desktop.c
                linux/unified_push.c linux/connector.c linux/request.c linux/tracker.c
                linux/scheduler.c linux/files.c linux/Core.cpp
  LINUX_GIO_DEFINE NV_NOTIFICATIONS_LINUX_HAS_GIO
  APPLE_SOURCES apple/Sources/NativeViewNotificationsAppleCore/core.m
                apple/Sources/NativeViewNotificationsAppleCore/content.m
                apple/Sources/NativeViewNotificationsAppleCore/push.m
                apple/Sources/NativeViewNotificationsAppleCore/hosts.m
                apple/Sources/NativeViewNotificationsAppleCore/attachments.m apple/Core.mm
  APPLE_PRIVATE_INCLUDES apple/Sources/NativeViewNotificationsAppleCore/include
  APPLE_WEAK_FRAMEWORKS UserNotifications
)
