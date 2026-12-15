#pragma once

#include <nv/notifications/NotificationsHybridSpec.generated.hpp>
#include <nv/notifications/host_helpers.hpp>

#include <atomic>
#include <cstdint>
#include <functional>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <thread>
#include <vector>

struct NvNotificationsWinHost;

namespace nv::notifications::windows {

/// Toast-mode registration passed to `WindowsNotificationsHost::configureToasts`.
///
/// Unpackaged apps provide `aumid` (e.g. `"Acme.Mail"`), `displayName`, and `activatorClsid`
/// (`"{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}"`, a GUID owned by the app); `iconPath` is an optional
/// absolute `.png`/`.ico` path. Packaged (MSIX) apps use their package identity and only set
/// `activatorClsid` to the manifest's `ToastNotificationActivation` CLSID.
struct ToastConfig {
  std::string aumid;
  std::string displayName;
  std::string iconPath;
  std::string activatorClsid;
};

/// Windows notifications host leaf over the canonical `windows/core.c` C11 core: WinRT toasts
/// (actions, inline reply, hero image, one-shot schedules, history; badges, WNS channels, and WNS
/// raw notifications as `push_received` when packaged) after `configureToasts`, and
/// `Shell_NotifyIconW` balloons before it.
class WindowsNotificationsHost final : public nv::hybrid::HybridNotificationsHost {
 public:
  WindowsNotificationsHost();
  ~WindowsNotificationsHost() override;

  WindowsNotificationsHost(const WindowsNotificationsHost&) = delete;
  WindowsNotificationsHost& operator=(const WindowsNotificationsHost&) = delete;

  void set_event_sink(NvDirectEventSink sink) noexcept { events_.set_event_sink(sink); }

  /// Switches to WinRT toasts; throws `DirectError(NV_MOD_UNSUPPORTED)` when unavailable (the
  /// host then keeps using balloons).
  void configureToasts(const ToastConfig& config);
  /// Deletes an unpackaged registry registration and returns to balloons. With `config`, works
  /// even when toasts were never configured in this process (uninstallers); without it, deletes
  /// the active registration.
  void unregisterToasts(const ToastConfig* config = nullptr);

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
  NvNotificationsWinHost* raw_ = nullptr;
  nv::notifications_detail::PendingEventRing events_;
  nv::notifications_detail::PermCancelTracker cancel_tracker_;
  void invalidatePushRegistration();

  std::mutex push_thread_mu_;
  std::thread push_thread_;
  std::atomic<uint64_t> push_request_id_{0u};
  std::atomic<uint64_t> push_c_id_{0u};
  std::atomic<uint64_t> push_c_seq_{0u};
  std::mutex push_state_mu_;
  uint64_t push_generation_ = 0u;
  std::optional<nv::hybrid::PushRegistration> push_registration_;
};

}  // namespace nv::notifications::windows
