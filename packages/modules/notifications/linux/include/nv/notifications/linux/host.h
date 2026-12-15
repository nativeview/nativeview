#pragma once

#include <nv/notifications/NotificationsHybridSpec.generated.hpp>
#include <nv/notifications/host_helpers.hpp>

#include <cstdint>
#include <functional>
#include <string_view>
#include <vector>

struct NvNotificationsLinuxHost;

namespace nv::notifications::linux_host {

/// Linux (`org.freedesktop.Notifications` over GIO GDBus) Direct-FFI Notifications host leaf,
/// delegating all D-Bus work to the canonical `linux/core.c` pure-C11 core.
class LinuxNotificationsHost final : public nv::hybrid::HybridNotificationsHost {
 public:
  LinuxNotificationsHost();
  ~LinuxNotificationsHost() override;

  LinuxNotificationsHost(const LinuxNotificationsHost&) = delete;
  LinuxNotificationsHost& operator=(const LinuxNotificationsHost&) = delete;

  void set_event_sink(NvDirectEventSink sink) noexcept { events_.set_event_sink(sink); }

  nv::hybrid::NotificationsCapabilities capabilities(NvSurfaceToken surface) override;
  nv::hybrid::NotificationPermission checkPermission(NvSurfaceToken surface) override;
  void requestPermission(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::function<void(int32_t, nv::hybrid::NotificationPermission)> on_done) override;
  void scheduleOrShow(NvSurfaceToken surface,
                      const nv::hybrid::NotificationRequest& request) override;
  void cancelNotification(NvSurfaceToken surface, std::string_view id) override;
  void cancelAll(NvSurfaceToken surface) override;
  void cancelAllPackage(NvSurfaceToken surface) override;
  std::vector<nv::hybrid::PendingNotificationInfo> listPending(NvSurfaceToken surface) override;
  std::vector<std::string> listDelivered(NvSurfaceToken surface) override;
  void upsertChannel(NvSurfaceToken surface,
                     const nv::hybrid::NotificationChannelSpec& channel) override;
  void deleteChannel(NvSurfaceToken surface, std::string_view channelId) override;
  void setBadgeCount(NvSurfaceToken surface, const std::optional<uint32_t>& count) override;
  void setForegroundPresentation(NvSurfaceToken surface,
                                 const nv::hybrid::ForegroundPresentation& policy) override;
  void registerPush(
      NvSurfaceToken surface,
      uint64_t request_id,
      const nv::hybrid::PushRegisterConfig& config,
      std::function<void(int32_t, nv::hybrid::PushRegistration)> on_done) override;
  void unregisterPush(NvSurfaceToken surface,
                      uint64_t request_id,
                      std::function<void(int32_t)> on_done) override;
  std::optional<nv::hybrid::PushRegistration> currentPushRegistration(
      NvSurfaceToken surface) override;
  std::vector<nv::hybrid::NotificationEventRecord> pollEvents(NvSurfaceToken surface) override;
  std::vector<nv::hybrid::PushMessageRecord> pollPushMessages(NvSurfaceToken surface) override;
  void cancel(NvSurfaceToken surface, uint64_t request_id) override;

 private:
  NvNotificationsLinuxHost* raw_ = nullptr;
  nv::notifications_detail::PendingEventRing events_;
  nv::notifications_detail::PermCancelTracker cancel_tracker_;
};

}  // namespace nv::notifications::linux_host
