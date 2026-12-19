#include <nv/notifications/linux/host.h>

#include <nv/notifications/c_abi.hpp>
#include <nv/notifications/linux/core.h>

#include <memory>
#include <utility>

namespace nv::notifications::linux_host {

static_assert(NV_NOTIFICATIONS_LINUX_OK == NV_MOD_OK, "Linux notifications OK mismatch");
static_assert(NV_NOTIFICATIONS_LINUX_UNSUPPORTED == NV_MOD_UNSUPPORTED,
              "Linux notifications UNSUPPORTED mismatch");
static_assert(NV_NOTIFICATIONS_LINUX_PERMISSION_DENIED == NV_MOD_PERMISSION_DENIED,
              "Linux notifications PERMISSION_DENIED mismatch");
static_assert(NV_NOTIFICATIONS_LINUX_INVALID_ARG == NV_MOD_INVALID_ARG,
              "Linux notifications INVALID_ARG mismatch");
static_assert(NV_NOTIFICATIONS_LINUX_NOT_FOUND == NV_MOD_NOT_FOUND,
              "Linux notifications NOT_FOUND mismatch");
static_assert(NV_NOTIFICATIONS_LINUX_CANCELLED == NV_MOD_CANCELLED,
              "Linux notifications CANCELLED mismatch");
static_assert(NV_NOTIFICATIONS_LINUX_IO_ERROR == NV_MOD_IO_ERROR,
              "Linux notifications IO_ERROR mismatch");
static_assert(NV_NOTIFICATIONS_LINUX_INTERNAL_ERROR == NV_MOD_INTERNAL_ERROR,
              "Linux notifications INTERNAL_ERROR mismatch");

namespace {

using nv::host::bytes_or_null;
using nv::notifications_detail::CShowRequest;
using nv::notifications_detail::PendingEventRing;
using nv::host::throw_if_status_error;
using nv::notifications_detail::validate_id;
using nv::notifications_detail::view;

nv::hybrid::PushRegistration unified_push_registration(const uint8_t* endpoint, size_t len) {
  nv::hybrid::PushRegistration reg{};
  reg.transport = nv::hybrid::PushTransportKind::UnifiedPush;
  reg.token.assign(reinterpret_cast<const char*>(endpoint), len);
  return reg;
}

void on_event(void* ctx, const NvNotifCEvent* ev) {
  if (ctx == nullptr || ev == nullptr || !nv::hybrid::is_valid_NotificationEventKind(ev->kind)) return;
  try {
    static_cast<PendingEventRing*>(ctx)->push_record(
        nv::notifications_detail::event_record(*ev, NV_NOTIFICATIONS_LINUX_NO_ACTION_INDEX));
  } catch (...) {
  }
}

void on_push_endpoint(void* ctx, int32_t status, const uint8_t* endpoint, size_t len) {
  if (ctx == nullptr || status != NV_MOD_OK || endpoint == nullptr || len == 0u) return;
  try {
    static_cast<PendingEventRing*>(ctx)->push_token_changed(unified_push_registration(endpoint, len));
  } catch (...) {
  }
}

/// Heap state of one async push request; freed by the C completion callback.
template <class Done>
struct PushRequest {
  nv::host::CancelTracker* tracker;
  uint64_t request_id;
  std::shared_ptr<std::atomic<bool>> flag;
  Done on_done;
};

template <class Done, class Invoke>
void finish_push(void* ctx, Invoke&& invoke) {
  std::unique_ptr<PushRequest<Done>> req(static_cast<PushRequest<Done>*>(ctx));
  try {
    if (!req->tracker->finish_and_check_suppressed(req->request_id, req->flag) && req->on_done) {
      invoke(req->on_done);
    }
  } catch (...) {
  }
}

using RegisterDone = std::function<void(int32_t, nv::hybrid::PushRegistration)>;
using UnregisterDone = std::function<void(int32_t)>;

void on_register_done(void* ctx, int32_t status, const uint8_t* endpoint, size_t len) {
  finish_push<RegisterDone>(ctx, [&](RegisterDone& done) {
    done(status, status == NV_MOD_OK ? unified_push_registration(endpoint, len)
                                     : nv::hybrid::PushRegistration{});
  });
}

void on_unregister_done(void* ctx, int32_t status, const uint8_t*, size_t) {
  finish_push<UnregisterDone>(ctx, [&](UnregisterDone& done) { done(status); });
}

}  // namespace

LinuxNotificationsHost::LinuxNotificationsHost() {
  const NvNotifCHostCallbacks cbs{&events_, &on_event,
                                  &nv::notifications_detail::push_message_to<PendingEventRing>,
                                  &on_push_endpoint};
  raw_ = nv_notifications_linux_create(&cbs);
}

LinuxNotificationsHost::~LinuxNotificationsHost() {
  events_.set_event_sink(NvDirectEventSink{nullptr, nullptr});
  cancel_tracker_.mark_destroyed();
  if (raw_ != nullptr) {
    nv_notifications_linux_destroy(raw_);
    raw_ = nullptr;
  }
}

nv::hybrid::NotificationsCapabilities LinuxNotificationsHost::capabilities(
    NvSurfaceToken /*surface*/) {
  NvHybridNotificationsCapabilities raw{};
  throw_if_status_error(nv_notifications_linux_capabilities(raw_, &raw),
                        "Linux notifications capabilities failed");
  return nv::hybrid::NotificationsCapabilities::from_abi(raw);
}

nv::hybrid::NotificationPermission LinuxNotificationsHost::checkPermission(
    NvSurfaceToken /*surface*/) {
  uint8_t perm_raw = 0u;
  throw_if_status_error(nv_notifications_linux_check_permission(raw_, &perm_raw),
                        "Linux notifications check_permission failed");
  return nv::hybrid::decode_NotificationPermission(perm_raw);
}

void LinuxNotificationsHost::requestPermission(
    NvSurfaceToken surface,
    uint64_t request_id,
    std::function<void(int32_t, nv::hybrid::NotificationPermission)> on_done) {
  nv::notifications_detail::run_sync_request_permission(
      *this, cancel_tracker_, surface, request_id, std::move(on_done));
}

void LinuxNotificationsHost::scheduleOrShow(NvSurfaceToken /*surface*/,
                                            const nv::hybrid::NotificationRequest& request) {
  // Same contract as Rust `validate_notification_request` (channel, attachments + MIME, action
  // kinds, empty optionals); the C core then re-validates and sanitizes what it renders.
  (void)nv::notifications_detail::sanitize_show_request(request);
  const CShowRequest c_req(request);
  throw_if_status_error(nv_notifications_linux_show(raw_, c_req.get()),
                        "Linux notifications schedule_or_show failed");
}

void LinuxNotificationsHost::cancelNotification(NvSurfaceToken /*surface*/, std::string_view id) {
  validate_id(id);
  throw_if_status_error(nv_notifications_linux_cancel(raw_, bytes_or_null(id), id.size()),
                        "Linux notifications cancel_notification failed");
}

void LinuxNotificationsHost::cancelAll(NvSurfaceToken /*surface*/) {
  throw_if_status_error(nv_notifications_linux_cancel_all(raw_),
                        "Linux notifications cancel_all failed");
}

void LinuxNotificationsHost::cancelAllPackage(NvSurfaceToken surface) {
  cancelAll(surface);
}

std::vector<nv::hybrid::PendingNotificationInfo> LinuxNotificationsHost::listPending(
    NvSurfaceToken /*surface*/) {
  nv::notifications_detail::PendingList out;
  const auto visit = [](void* ctx, const NvNotifCPendingInfo* info) {
    nv::notifications_detail::append_pending(ctx, [info] {
      nv::hybrid::PendingNotificationInfo p{};
      p.id = std::string(view(info->id));
      p.title = std::string(view(info->title));
      if (info->has_next_fire != 0u) p.nextFireUnixMs = info->next_fire_unix_ms;
      p.repeats = info->repeats != 0u;
      return p;
    });
  };
  throw_if_status_error(nv_notifications_linux_list_pending(raw_, visit, &out),
                        "Linux notifications list_pending failed");
  return out;
}

std::vector<std::string> LinuxNotificationsHost::listDelivered(NvSurfaceToken /*surface*/) {
  std::vector<std::string> out;
  const auto visit = [](void* ctx, const uint8_t* id, size_t len) {
    try {
      static_cast<std::vector<std::string>*>(ctx)->emplace_back(reinterpret_cast<const char*>(id),
                                                                len);
    } catch (...) {
    }
  };
  throw_if_status_error(nv_notifications_linux_list_delivered(raw_, visit, &out),
                        "Linux notifications list_delivered failed");
  return out;
}

void LinuxNotificationsHost::upsertChannel(
    NvSurfaceToken /*surface*/,
    const nv::hybrid::NotificationChannelSpec& channel) {
  (void)nv::notifications_detail::sanitize_channel_spec(channel);
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "upsert_channel unsupported on Linux");
}

void LinuxNotificationsHost::deleteChannel(NvSurfaceToken /*surface*/,
                                           std::string_view channelId) {
  nv::notifications_detail::validate_channel_id(channelId);
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "delete_channel unsupported on Linux");
}

void LinuxNotificationsHost::setBadgeCount(NvSurfaceToken /*surface*/,
                                           const std::optional<uint32_t>& count) {
  const uint32_t value = count.value_or(0u);
  throw_if_status_error(nv_notifications_linux_set_badge(raw_, value, value > 0u ? 1u : 0u),
                        "Linux notifications set_badge_count failed");
}

void LinuxNotificationsHost::setForegroundPresentation(
    NvSurfaceToken /*surface*/,
    const nv::hybrid::ForegroundPresentation& /*policy*/) {
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED,
                              "set_foreground_presentation unsupported on Linux");
}

void LinuxNotificationsHost::registerPush(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    const nv::hybrid::PushRegisterConfig& config,
    std::function<void(int32_t, nv::hybrid::PushRegistration)> on_done) {
  try {
    nv::notifications_detail::validate_push_register_config(config);
  } catch (const nv::host::DirectError& err) {
    if (on_done) on_done(err.code(), nv::hybrid::PushRegistration{});
    return;
  }
  auto flag = cancel_tracker_.register_or_suppress(request_id);
  if (!flag) return;
  auto* req = new PushRequest<RegisterDone>{&cancel_tracker_, request_id, flag, std::move(on_done)};
  const std::string_view vapid =
      config.vapidPublicKey.has_value() ? std::string_view(*config.vapidPublicKey) : std::string_view{};
  const int32_t rc = nv_notifications_linux_register_push(raw_, bytes_or_null(vapid), vapid.size(),
                                                          &on_register_done, req);
  if (rc != NV_MOD_OK) on_register_done(req, rc, nullptr, 0u);
}

void LinuxNotificationsHost::unregisterPush(NvSurfaceToken /*surface*/,
                                            uint64_t request_id,
                                            std::function<void(int32_t)> on_done) {
  auto flag = cancel_tracker_.register_or_suppress(request_id);
  if (!flag) return;
  auto* req = new PushRequest<UnregisterDone>{&cancel_tracker_, request_id, flag, std::move(on_done)};
  const int32_t rc = nv_notifications_linux_unregister_push(raw_, &on_unregister_done, req);
  if (rc != NV_MOD_OK) on_unregister_done(req, rc, nullptr, 0u);
}

std::optional<nv::hybrid::PushRegistration> LinuxNotificationsHost::currentPushRegistration(
    NvSurfaceToken /*surface*/) {
  std::optional<nv::hybrid::PushRegistration> out;
  const auto visit = [](void* ctx, int32_t, const uint8_t* endpoint, size_t len) {
    try {
      *static_cast<std::optional<nv::hybrid::PushRegistration>*>(ctx) =
          unified_push_registration(endpoint, len);
    } catch (...) {
    }
  };
  const int32_t rc = nv_notifications_linux_current_push(raw_, visit, &out);
  if (rc != NV_MOD_NOT_FOUND) throw_if_status_error(rc, "Linux current_push_registration failed");
  return out;
}

std::vector<nv::hybrid::NotificationEventRecord> LinuxNotificationsHost::pollEvents(
    NvSurfaceToken /*surface*/) {
  return events_.drain();
}

std::vector<nv::hybrid::PushMessageRecord> LinuxNotificationsHost::pollPushMessages(
    NvSurfaceToken /*surface*/) {
  return events_.drain_push();
}

void LinuxNotificationsHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) {
  cancel_tracker_.cancel(request_id);
}

namespace {
struct NotificationsLinuxAutoRegister {
  NotificationsLinuxAutoRegister() {
    auto shared_host = std::make_shared<std::shared_ptr<LinuxNotificationsHost>>();
    auto shared_mu = std::make_shared<std::mutex>();
    auto ensure_host = [shared_host, shared_mu]() -> std::shared_ptr<LinuxNotificationsHost> {
      std::lock_guard<std::mutex> lock(*shared_mu);
      if (!*shared_host) *shared_host = std::make_shared<LinuxNotificationsHost>();
      return *shared_host;
    };
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::NotificationsProvider>(
        nv::hybrid::NotificationsClient::kServiceId,
        [ensure_host]() -> std::shared_ptr<nv::hybrid::NotificationsProvider> {
          return ensure_host();
        });
    nv::host::ServiceRegistry::register_default_event_transport_factory(
        nv::hybrid::NotificationsClient::kServiceId,
        [ensure_host]() -> std::shared_ptr<nv::host::ServiceTransport> {
          auto host = ensure_host();
          auto hub = std::make_shared<nv::host::LocalEventHub>();
          host->set_event_sink(hub->direct_event_sink());
          return hub;
        });
  }
};
const NotificationsLinuxAutoRegister g_notifications_linux_autoregister{};
}  // namespace

}  // namespace nv::notifications::linux_host

extern "C" void nv_notifications_linux_autoregister_anchor() noexcept {}
