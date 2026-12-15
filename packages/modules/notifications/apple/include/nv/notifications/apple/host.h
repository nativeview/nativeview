#pragma once

#include <nv/notifications/NotificationsHybridSpec.generated.hpp>
#include <nv/notifications/host_helpers.hpp>

#include <atomic>
#include <cstdint>
#include <functional>
#include <memory>
#include <mutex>
#include <utility>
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
  void set_event_sink(NvDirectEventSink sink) noexcept;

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
  NvNotificationsAppleHost* ensure_raw() noexcept;
  std::shared_ptr<nv::notifications_detail::PermCancelTracker> ensure_cancel_tracker();

  std::mutex raw_mu_;
  std::atomic<NvNotificationsAppleHost*> raw_{nullptr};
  bool destroyed_ = false;
  nv::notifications_detail::PendingEventRing events_;
  std::shared_ptr<nv::notifications_detail::PermCancelTracker> cancel_tracker_;
  /// `request_id` -> core sequence number of in-flight async requests (bounded), for `cancel`.
  std::mutex seq_mu_;
  std::vector<std::pair<uint64_t, uint64_t>> core_seqs_;
  void track_seq(uint64_t request_id, uint64_t seq);
};

}  // namespace nv::notifications::apple
