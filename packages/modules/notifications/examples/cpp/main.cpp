#include <cassert>
#include <future>
#include <iostream>
#include <memory>
#include <vector>

#include <nv/notifications/NotificationsHybridSpec.generated.hpp>

using namespace nv::hybrid;

class DemoNotificationsProvider final : public NotificationsProvider {
 public:
  NotificationsCapabilities capabilities(NvSurfaceToken) override { return NotificationsCapabilities{}; }
  NotificationPermission checkPermission(NvSurfaceToken) override { return perm_; }
  void requestPermission(NvSurfaceToken, uint64_t, std::function<void(int32_t, NotificationPermission)> on_done) override {
    perm_ = NotificationPermission::Granted;
    on_done(NV_MOD_OK, perm_);
  }
  void scheduleOrShow(NvSurfaceToken, const NotificationRequest& req) override { delivered_.push_back(req.id); }
  void cancelNotification(NvSurfaceToken, std::string_view) override {}
  void cancelAll(NvSurfaceToken) override { delivered_.clear(); }
  void cancelAllPackage(NvSurfaceToken) override { delivered_.clear(); }
  std::vector<PendingNotificationInfo> listPending(NvSurfaceToken) override { return {}; }
  std::vector<std::string> listDelivered(NvSurfaceToken) override { return delivered_; }
  void upsertChannel(NvSurfaceToken, const NotificationChannelSpec&) override {}
  void deleteChannel(NvSurfaceToken, std::string_view) override {}
  void setBadgeCount(NvSurfaceToken, const std::optional<uint32_t>&) override {}
  void setForegroundPresentation(NvSurfaceToken, const ForegroundPresentation&) override {}
  void registerPush(NvSurfaceToken, uint64_t, const PushRegisterConfig&, std::function<void(int32_t, PushRegistration)> on_done) override {
    on_done(NV_MOD_UNSUPPORTED, PushRegistration{});
  }
  void unregisterPush(NvSurfaceToken, uint64_t, std::function<void(int32_t)> on_done) override { on_done(NV_MOD_OK); }
  std::optional<PushRegistration> currentPushRegistration(NvSurfaceToken) override { return std::nullopt; }
  std::vector<NotificationEventRecord> pollEvents(NvSurfaceToken) override { return {}; }
  std::vector<PushMessageRecord> pollPushMessages(NvSurfaceToken) override { return {}; }

 private:
  NotificationPermission perm_ = NotificationPermission::NotDetermined;
  std::vector<std::string> delivered_;
};

int main() {
  auto provider = std::make_shared<DemoNotificationsProvider>();
  nv::host::ServiceRegistry::register_provider(NotificationsClient::kServiceId, provider);

  std::promise<nv::host::Expected<NotificationPermission, DirectError>> perm_promise;
  auto perm_fut = perm_promise.get_future();

  // #region quickstart
  nv::hybrid::NotificationsClient notifications;
  auto perm_call = notifications.request_permission([&](auto res) {
    perm_promise.set_value(std::move(res));
  });
  auto perm = perm_fut.get();

  nv::hybrid::NotificationRequest req{};
  req.id = "sync-done";
  req.title = "Sync complete";
  req.body = "All files are up to date.";
  auto shown = notifications.schedule_or_show(req);
  auto delivered = notifications.list_delivered();
  // #endregion quickstart

  assert(perm.has_value() && *perm == NotificationPermission::Granted);
  assert(shown.has_value());
  assert(delivered.has_value() && delivered->size() == 1 && (*delivered)[0] == "sync-done");

  nv::host::ServiceRegistry::unregister_provider(NotificationsClient::kServiceId);
  std::cout << "C++ NotificationsClient example passed: " << (*delivered)[0] << "\n";
  return 0;
}
