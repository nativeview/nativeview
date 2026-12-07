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

  nv::hybrid::NotificationPermission checkPermission(NvSurfaceToken surface) override;
  void requestPermission(
      NvSurfaceToken surface,
      uint64_t request_id,
      std::function<void(int32_t, nv::hybrid::NotificationPermission)> on_done) override;
  void scheduleOrShow(NvSurfaceToken surface,
                      const nv::hybrid::NotificationRequest& request) override;
  void cancelNotification(NvSurfaceToken surface, std::string_view id) override;
  void cancelAll(NvSurfaceToken surface) override;
  std::vector<nv::hybrid::NotificationEventRecord> pollEvents(NvSurfaceToken surface) override;
  void cancel(NvSurfaceToken surface, uint64_t request_id) override;

 private:
  NvNotificationsLinuxHost* raw_ = nullptr;
  nv::notifications_detail::PendingEventRing events_;
  nv::notifications_detail::PermCancelTracker cancel_tracker_;
};

}  // namespace nv::notifications::linux_host
