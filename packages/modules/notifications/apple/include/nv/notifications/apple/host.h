#pragma once

#include <nv/notifications/NotificationsHybridSpec.generated.hpp>
#include <nv/notifications/host_helpers.hpp>

#include <cstdint>
#include <functional>
#include <memory>
#include <string_view>
#include <vector>

struct NvNotificationsAppleHost;

namespace nv::notifications::apple {

/// Apple (`UNUserNotificationCenter`) Direct-FFI Notifications host leaf, delegating all OS work
/// to the canonical `NativeViewNotificationsAppleCore` ObjC core.
class AppleNotificationsHost final : public nv::hybrid::HybridNotificationsHost {
 public:
  AppleNotificationsHost();
  ~AppleNotificationsHost() override;

  AppleNotificationsHost(const AppleNotificationsHost&) = delete;
  AppleNotificationsHost& operator=(const AppleNotificationsHost&) = delete;

  [[nodiscard]] static bool is_bundled() noexcept;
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
  NvNotificationsAppleHost* raw_ = nullptr;
  nv::notifications_detail::PendingEventRing events_;
  std::shared_ptr<nv::notifications_detail::PermCancelTracker> cancel_tracker_;
};

}  // namespace nv::notifications::apple
