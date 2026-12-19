#include <nv/notifications/c_abi.hpp>
#include <nv/notifications/windows/host.h>

#include "core.h"

#include <utility>

namespace nv::notifications::windows {

namespace {

using nv::host::bytes_or_null;
using nv::notifications_detail::PendingEventRing;
using nv::notifications_detail::sanitize_show_request;
using nv::host::throw_if_status_error;
using nv::notifications_detail::validate_id;

std::string to_string(NvNotificationsWinStr s) {
  return s.len == 0u ? std::string{} : std::string(reinterpret_cast<const char*>(s.ptr), s.len);
}

NvNotificationsWinStr to_str(std::string_view s) noexcept {
  return NvNotificationsWinStr{bytes_or_null(s), s.size()};
}

NvNotificationsWinStr to_opt_str(const std::optional<std::string>& s) noexcept {
  return s.has_value() ? to_str(std::string_view(*s)) : NvNotificationsWinStr{nullptr, 0u};
}

void on_win_event(void* ctx, const NvNotificationsWinEvent* ev) {
  if (ctx == nullptr || ev == nullptr) return;
  try {
    nv::hybrid::NotificationEventRecord rec{};
    if (!nv::hybrid::is_valid_NotificationEventKind(ev->kind)) return;
    rec.kind = static_cast<nv::hybrid::NotificationEventKind>(ev->kind);
    rec.id = to_string(ev->id);
    if (ev->action_id.len > 0u) rec.actionId = to_string(ev->action_id);
    if (ev->action_index != NV_NOTIFICATIONS_WIN_NO_ACTION_INDEX) rec.actionIndex = ev->action_index;
    if (ev->has_reply) rec.replyText = to_string(ev->reply);
    if (ev->url.len > 0u) rec.url = to_string(ev->url);
    rec.foreground = ev->foreground != 0u;
    rec.data.reserve(ev->data_count);
    for (size_t i = 0u; i < ev->data_count; ++i) {
      rec.data.push_back({to_string(ev->data[i].key), to_string(ev->data[i].value)});
    }
    static_cast<PendingEventRing*>(ctx)->push_record(std::move(rec));
  } catch (...) {
    // Never propagate C++ exceptions across the C callback boundary.
  }
}

}  // namespace

WindowsNotificationsHost::WindowsNotificationsHost() {
  raw_ = nv_notifications_win_create(
      &on_win_event, &nv::notifications_detail::push_message_to<PendingEventRing>, &events_);
}

WindowsNotificationsHost::~WindowsNotificationsHost() {
  events_.set_event_sink(NvDirectEventSink{nullptr, nullptr});
  cancel_tracker_.mark_destroyed();
  // Abort an in-flight WNS wait so the join below returns promptly.
  nv_notifications_win_cancel_push(raw_, 0u);
  std::thread worker;
  {
    std::lock_guard<std::mutex> lock(push_thread_mu_);
    worker = std::move(push_thread_);
  }
  if (worker.joinable()) worker.join();
  if (raw_ != nullptr) {
    nv_notifications_win_destroy(raw_);
    raw_ = nullptr;
  }
}

namespace {

NvNotificationsWinToastConfig to_c_config(const ToastConfig& config) noexcept {
  return NvNotificationsWinToastConfig{to_str(config.aumid), to_str(config.displayName),
                                       to_str(config.iconPath), to_str(config.activatorClsid)};
}

}  // namespace

void WindowsNotificationsHost::invalidatePushRegistration() {
  std::lock_guard<std::mutex> lock(push_state_mu_);
  push_registration_.reset();
  push_generation_ += 1u;
}

void WindowsNotificationsHost::configureToasts(const ToastConfig& config) {
  const NvNotificationsWinToastConfig c_config = to_c_config(config);
  const int32_t rc = nv_notifications_win_configure_toasts(raw_, &c_config);
  // A successful reconfigure retired the previous engine and its WNS channel.
  if (rc == NV_MOD_OK) invalidatePushRegistration();
  throw_if_status_error(rc, "Windows notifications configure_toasts failed");
}

void WindowsNotificationsHost::unregisterToasts(const ToastConfig* config) {
  const NvNotificationsWinToastConfig c_config =
      config != nullptr ? to_c_config(*config) : NvNotificationsWinToastConfig{};
  const int32_t rc =
      nv_notifications_win_unregister_toasts(raw_, config != nullptr ? &c_config : nullptr);
  if (rc == NV_MOD_OK) invalidatePushRegistration();
  throw_if_status_error(rc, "Windows notifications unregister_toasts failed");
}

nv::hybrid::NotificationsCapabilities WindowsNotificationsHost::capabilities(
    NvSurfaceToken /*surface*/) {
  NvHybridNotificationsCapabilities raw{};
  throw_if_status_error(nv_notifications_win_capabilities(raw_, &raw),
                        "Windows notifications capabilities failed");
  return nv::hybrid::NotificationsCapabilities::from_abi(raw);
}

nv::hybrid::NotificationPermission WindowsNotificationsHost::checkPermission(
    NvSurfaceToken /*surface*/) {
  uint8_t perm_raw = 0u;
  throw_if_status_error(nv_notifications_win_check_permission(raw_, &perm_raw),
                        "Windows notifications check_permission failed");
  return nv::hybrid::decode_NotificationPermission(perm_raw);
}

void WindowsNotificationsHost::requestPermission(
    NvSurfaceToken surface,
    uint64_t request_id,
    std::function<void(int32_t, nv::hybrid::NotificationPermission)> on_done) {
  nv::notifications_detail::run_sync_request_permission(
      *this, cancel_tracker_, surface, request_id, std::move(on_done));
}

void WindowsNotificationsHost::scheduleOrShow(NvSurfaceToken /*surface*/,
                                              const nv::hybrid::NotificationRequest& request) {
  const auto clean = sanitize_show_request(request);
  std::vector<NvNotificationsWinAction> actions;
  actions.reserve(clean.action_specs.size());
  for (const auto& a : clean.action_specs) {
    NvNotificationsWinAction c_action{};
    c_action.id = to_str(a.id);
    c_action.label = to_str(a.label);
    c_action.placeholder = to_opt_str(a.inputPlaceholder);
    c_action.submit_label = to_opt_str(a.submitLabel);
    c_action.kind = static_cast<uint8_t>(a.kind);
    c_action.foreground = static_cast<uint8_t>(a.foreground ? 1u : 0u);
    c_action.destructive = static_cast<uint8_t>(a.destructive ? 1u : 0u);
    actions.push_back(c_action);
  }
  std::vector<NvNotificationsWinAttachment> attachments;
  attachments.reserve(clean.attachments.size());
  for (const auto& att : clean.attachments) {
    attachments.push_back({to_str(att.uri), static_cast<uint8_t>(att.kind)});
  }
  std::vector<NvNotificationsWinData> data;
  data.reserve(clean.data.size());
  for (const auto& entry : clean.data) {
    data.push_back({to_str(entry.key), to_str(entry.value)});
  }

  NvNotificationsWinShowRequest c_req{};
  c_req.id = to_str(clean.id);
  c_req.title = to_str(clean.title);
  c_req.body = to_str(clean.body);
  c_req.subtitle = to_opt_str(clean.subtitle);
  c_req.url = to_opt_str(clean.url);
  c_req.actions = actions.data();
  c_req.action_count = actions.size();
  c_req.attachments = attachments.data();
  c_req.attachment_count = attachments.size();
  c_req.data = data.data();
  c_req.data_count = data.size();
  if (clean.trigger.has_value()) c_req.trigger = clean.trigger->to_abi();
  c_req.has_badge = static_cast<uint8_t>(request.badge.has_value() ? 1u : 0u);
  c_req.badge = request.badge.value_or(0u);
  c_req.urgency = static_cast<uint8_t>(request.urgency);
  c_req.silent = static_cast<uint8_t>(request.silent ? 1u : 0u);
  NvNotifCLive c_live{};
  if (request.live.has_value()) {
    c_live = nv::notifications_detail::to_c_live(*request.live);
    c_req.live = &c_live;
  }
  throw_if_status_error(nv_notifications_win_show(raw_, &c_req),
                        "Windows notifications schedule_or_show failed");
}

void WindowsNotificationsHost::cancelNotification(NvSurfaceToken /*surface*/, std::string_view id) {
  validate_id(id);
  throw_if_status_error(nv_notifications_win_cancel(raw_, bytes_or_null(id), id.size()),
                        "Windows notifications cancel_notification failed");
}

void WindowsNotificationsHost::cancelAll(NvSurfaceToken /*surface*/) {
  throw_if_status_error(nv_notifications_win_cancel_all(raw_),
                        "Windows notifications cancel_all failed");
}

void WindowsNotificationsHost::cancelAllPackage(NvSurfaceToken surface) {
  cancelAll(surface);
}

std::vector<nv::hybrid::PendingNotificationInfo> WindowsNotificationsHost::listPending(
    NvSurfaceToken /*surface*/) {
  nv::notifications_detail::PendingList out;
  const auto collect = [](void* ctx, const NvNotificationsWinPending* item) {
    nv::notifications_detail::append_pending(ctx, [item] {
      nv::hybrid::PendingNotificationInfo info{};
      info.id = to_string(item->id);
      info.title = to_string(item->title);
      info.nextFireUnixMs = item->next_fire_unix_ms;
      return info;
    });
  };
  throw_if_status_error(nv_notifications_win_list_pending(raw_, collect, &out),
                        "Windows notifications list_pending failed");
  return out;
}

std::vector<std::string> WindowsNotificationsHost::listDelivered(NvSurfaceToken /*surface*/) {
  std::vector<std::string> out;
  const auto collect = [](void* ctx, const uint8_t* id, size_t id_len) {
    auto* list = static_cast<std::vector<std::string>*>(ctx);
    if (list->size() < NV_MAX_NOTIFICATION_PENDING_LIST) {
      list->emplace_back(reinterpret_cast<const char*>(id), id_len);
    }
  };
  throw_if_status_error(nv_notifications_win_list_delivered(raw_, collect, &out),
                        "Windows notifications list_delivered failed");
  return out;
}

void WindowsNotificationsHost::upsertChannel(
    NvSurfaceToken /*surface*/,
    const nv::hybrid::NotificationChannelSpec& /*channel*/) {
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "Windows has no notification channels");
}

void WindowsNotificationsHost::deleteChannel(NvSurfaceToken /*surface*/,
                                             std::string_view /*channelId*/) {
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "Windows has no notification channels");
}

void WindowsNotificationsHost::setBadgeCount(NvSurfaceToken /*surface*/,
                                             const std::optional<uint32_t>& count) {
  throw_if_status_error(
      nv_notifications_win_set_badge(raw_, static_cast<uint8_t>(count.has_value() ? 1u : 0u),
                                     count.value_or(0u)),
      "Windows notifications set_badge_count failed");
}

void WindowsNotificationsHost::setForegroundPresentation(
    NvSurfaceToken /*surface*/,
    const nv::hybrid::ForegroundPresentation& /*policy*/) {
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED,
                              "Windows always presents toasts while the app is in the foreground");
}

void WindowsNotificationsHost::registerPush(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    const nv::hybrid::PushRegisterConfig& /*config*/,
    std::function<void(int32_t, nv::hybrid::PushRegistration)> on_done) {
  auto flag = cancel_tracker_.register_or_suppress(request_id);
  if (!flag) return;
  // One WNS request at a time: a newer request supersedes (cancels) the in-flight one, whose
  // `on_done` is then suppressed. The superseded worker is joined outside every lock (it returns
  // within one 20 ms poll); a request made from inside its own `on_done` detaches it instead.
  const uint64_t previous_request = push_request_id_.exchange(request_id);
  if (previous_request != 0u) cancel_tracker_.cancel(previous_request);
  nv_notifications_win_cancel_push(raw_, push_c_id_.load());
  std::thread previous;
  const uint64_t c_id = push_c_seq_.fetch_add(1u) + 1u;
  uint64_t generation = 0u;
  {
    std::lock_guard<std::mutex> state(push_state_mu_);
    generation = push_generation_;
  }
  {
    std::lock_guard<std::mutex> lock(push_thread_mu_);
    previous = std::move(push_thread_);
    push_c_id_.store(c_id);
    // WNS channel creation blocks for up to 30 s; never run it on the caller's (UI) thread.
    push_thread_ = std::thread([this, request_id, c_id, generation, flag,
                                on_done = std::move(on_done)]() {
      std::string uri;
      const auto collect = [](void* ctx, const uint8_t* bytes, size_t len) {
        static_cast<std::string*>(ctx)->assign(reinterpret_cast<const char*>(bytes), len);
      };
      const int32_t rc = nv_notifications_win_register_push(raw_, c_id, collect, &uri);
      nv::hybrid::PushRegistration reg{};
      if (rc == NV_MOD_OK) {
        reg.transport = nv::hybrid::PushTransportKind::Wns;
        reg.token = std::move(uri);
        std::lock_guard<std::mutex> state(push_state_mu_);
        // A later unregister/reconfigure wins over this (stale) completion.
        if (push_generation_ == generation) push_registration_ = reg;
      }
      uint64_t expected = request_id;
      (void)push_request_id_.compare_exchange_strong(expected, 0u);
      if (cancel_tracker_.finish_and_check_suppressed(request_id, flag) || !on_done) return;
      on_done(rc, std::move(reg));
    });
  }
  if (previous.joinable()) {
    if (previous.get_id() == std::this_thread::get_id()) {
      previous.detach();
    } else {
      previous.join();
    }
  }
}

void WindowsNotificationsHost::unregisterPush(NvSurfaceToken /*surface*/,
                                              uint64_t request_id,
                                              std::function<void(int32_t)> on_done) {
  auto flag = cancel_tracker_.register_or_suppress(request_id);
  if (!flag) return;
  const int32_t rc = nv_notifications_win_unregister_push(raw_);
  if (rc == NV_MOD_OK) invalidatePushRegistration();
  if (cancel_tracker_.finish_and_check_suppressed(request_id, flag) || !on_done) return;
  on_done(rc);
}

std::optional<nv::hybrid::PushRegistration> WindowsNotificationsHost::currentPushRegistration(
    NvSurfaceToken /*surface*/) {
  std::lock_guard<std::mutex> lock(push_state_mu_);
  return push_registration_;
}

std::vector<nv::hybrid::NotificationEventRecord> WindowsNotificationsHost::pollEvents(
    NvSurfaceToken /*surface*/) {
  return events_.drain();
}

std::vector<nv::hybrid::PushMessageRecord> WindowsNotificationsHost::pollPushMessages(
    NvSurfaceToken /*surface*/) {
  return events_.drain_push();
}

void WindowsNotificationsHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) {
  cancel_tracker_.cancel(request_id);
  if (request_id != 0u && push_request_id_.load() == request_id) {
    nv_notifications_win_cancel_push(raw_, push_c_id_.load());
  }
}

namespace {
struct NotificationsWinAutoRegister {
  NotificationsWinAutoRegister() {
    auto shared_host = std::make_shared<std::shared_ptr<WindowsNotificationsHost>>();
    auto shared_mu = std::make_shared<std::mutex>();
    auto ensure_host = [shared_host, shared_mu]() -> std::shared_ptr<WindowsNotificationsHost> {
      std::lock_guard<std::mutex> lock(*shared_mu);
      if (!*shared_host) *shared_host = std::make_shared<WindowsNotificationsHost>();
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
const NotificationsWinAutoRegister g_notifications_win_autoregister{};
}  // namespace

}  // namespace nv::notifications::windows

extern "C" void nv_notifications_win_autoregister_anchor() noexcept {}
