#include <nv/notifications/apple/host.h>

#include <nv/notifications/apple/core.h>

#include <memory>
#include <utility>

namespace nv::notifications::apple {

static_assert(NV_NOTIFICATIONS_APPLE_OK == NV_MOD_OK, "Apple notifications OK mismatch");
static_assert(NV_NOTIFICATIONS_APPLE_UNSUPPORTED == NV_MOD_UNSUPPORTED,
              "Apple notifications UNSUPPORTED mismatch");
static_assert(NV_NOTIFICATIONS_APPLE_PERMISSION_DENIED == NV_MOD_PERMISSION_DENIED,
              "Apple notifications PERMISSION_DENIED mismatch");
static_assert(NV_NOTIFICATIONS_APPLE_INVALID_ARG == NV_MOD_INVALID_ARG,
              "Apple notifications INVALID_ARG mismatch");
static_assert(NV_NOTIFICATIONS_APPLE_IO_ERROR == NV_MOD_IO_ERROR,
              "Apple notifications IO_ERROR mismatch");
static_assert(NV_NOTIFICATIONS_APPLE_INTERNAL_ERROR == NV_MOD_INTERNAL_ERROR,
              "Apple notifications INTERNAL_ERROR mismatch");
static_assert(NV_NOTIFICATIONS_APPLE_CANCELLED == NV_MOD_CANCELLED,
              "Apple notifications CANCELLED mismatch");
static_assert(NV_NOTIFICATIONS_EVENT_REPLIED ==
                  static_cast<uint8_t>(nv::hybrid::NotificationEventKind::Replied),
              "Apple notifications REPLIED mismatch");
static_assert(NV_NOTIF_ACTION_TEXT_INPUT ==
                  static_cast<uint8_t>(nv::hybrid::NotificationActionKind::TextInput),
              "Apple notifications TEXT_INPUT mismatch");

namespace {

using nv::notifications_detail::PendingEventRing;
using nv::host::throw_if_status_error;

NvNotificationsAppleStr slice(std::string_view s) noexcept {
  return NvNotificationsAppleStr{reinterpret_cast<const uint8_t*>(s.data()), s.size()};
}

NvNotificationsAppleStr opt_slice(const std::optional<std::string>& s) noexcept {
  return s.has_value() ? slice(std::string_view(*s)) : NvNotificationsAppleStr{nullptr, 0u};
}

std::optional<std::string> owned(NvNotificationsAppleStr s) {
  if (s.ptr == nullptr) return std::nullopt;
  return std::string(reinterpret_cast<const char*>(s.ptr), s.len);
}

std::vector<nv::hybrid::NotificationDataEntry> owned_data(const NvNotificationsAppleDataEntry* data,
                                                          size_t count) {
  std::vector<nv::hybrid::NotificationDataEntry> out;
  for (size_t i = 0u; data != nullptr && i < count; ++i) {
    if (!nv_notif_validate_data_entry(data[i].key.ptr, data[i].key.len, data[i].value.ptr,
                                      data[i].value.len)) {
      continue;
    }
    out.push_back({owned(data[i].key).value_or(""), owned(data[i].value).value_or("")});
  }
  return out;
}

nv::hybrid::PushRegistration apns(std::string token, uint8_t sandbox) {
  nv::hybrid::PushRegistration reg{};
  reg.transport = nv::hybrid::PushTransportKind::Apns;
  reg.token = std::move(token);
  reg.sandbox = sandbox != 0u;
  return reg;
}

void on_apple_event(void* ctx, const NvNotificationsAppleEvent* ev) {
  if (ctx == nullptr || ev == nullptr || !nv_notif_validate_id(ev->id.ptr, ev->id.len) ||
      !nv::hybrid::is_valid_NotificationEventKind(ev->kind)) {
    return;
  }
  try {
    nv::hybrid::NotificationEventRecord rec{};
    rec.kind = static_cast<nv::hybrid::NotificationEventKind>(ev->kind);
    rec.id = *owned(ev->id);
    rec.isRemote = ev->is_remote != 0u;
    rec.foreground = ev->foreground != 0u;
    if (rec.kind != nv::hybrid::NotificationEventKind::Dismissed) {
      if (nv_notif_validate_action_id(ev->action_id.ptr, ev->action_id.len)) {
        rec.actionId = owned(ev->action_id);
      }
      if (ev->action_index < NV_MAX_NOTIFICATION_ACTIONS) rec.actionIndex = ev->action_index;
      if (nv_notif_validate_url(ev->url.ptr, ev->url.len)) rec.url = owned(ev->url);
      if (rec.kind == nv::hybrid::NotificationEventKind::Replied) {
        rec.replyText = owned(ev->reply_text).value_or("");
      }
      rec.data = owned_data(ev->data, ev->data_count);
    }
    static_cast<PendingEventRing*>(ctx)->push_record(std::move(rec));
  } catch (...) {
  }
}

void on_apple_push_token(void* ctx, NvNotificationsAppleStr token, uint8_t sandbox) {
  if (ctx == nullptr || token.ptr == nullptr || token.len == 0u) return;
  try {
    static_cast<PendingEventRing*>(ctx)->push_token_changed(apns(*owned(token), sandbox));
  } catch (...) {
  }
}

void on_apple_push_message(void* ctx, const NvNotificationsApplePushMessage* msg) {
  if (ctx == nullptr || msg == nullptr || !nv_notif_validate_id(msg->id.ptr, msg->id.len)) return;
  try {
    nv::hybrid::PushMessageRecord rec{};
    rec.id = *owned(msg->id);
    rec.title = owned(msg->title);
    rec.body = owned(msg->body);
    if (nv_notif_validate_url(msg->url.ptr, msg->url.len)) rec.url = owned(msg->url);
    rec.silent = msg->silent != 0u;
    rec.data = owned_data(msg->data, msg->data_count);
    rec.receivedUnixMs = msg->received_unix_ms;
    static_cast<PendingEventRing*>(ctx)->push_message(std::move(rec));
  } catch (...) {
  }
}

template <typename T>
struct CallbackState {
  uint64_t request_id = 0u;
  std::shared_ptr<nv::host::CancelTracker> tracker;
  std::shared_ptr<std::atomic<bool>> cancelled;
  std::function<void(int32_t, T)> on_done;

  void finish(int32_t status, T value) {
    if (tracker->finish_and_check_suppressed(request_id, cancelled) || !on_done) return;
    try {
      on_done(status, std::move(value));
    } catch (...) {
    }
  }
};

template <typename T>
std::unique_ptr<CallbackState<T>> track(const std::shared_ptr<nv::host::CancelTracker>& tracker,
                                        uint64_t request_id,
                                        std::function<void(int32_t, T)> on_done) {
  auto flag = tracker->register_or_suppress(request_id);
  if (!flag) return nullptr;
  return std::unique_ptr<CallbackState<T>>(
      new CallbackState<T>{request_id, tracker, std::move(flag), std::move(on_done)});
}

void on_apple_perm_done(void* ctx, int32_t status, uint8_t perm_raw) {
  std::unique_ptr<CallbackState<nv::hybrid::NotificationPermission>> state(
      static_cast<CallbackState<nv::hybrid::NotificationPermission>*>(ctx));
  state->finish(status, nv::hybrid::is_valid_NotificationPermission(perm_raw)
                            ? static_cast<nv::hybrid::NotificationPermission>(perm_raw)
                            : nv::hybrid::NotificationPermission::NotDetermined);
}

void on_apple_register_done(void* ctx, int32_t status, NvNotificationsAppleStr token, uint8_t sandbox) {
  std::unique_ptr<CallbackState<nv::hybrid::PushRegistration>> state(
      static_cast<CallbackState<nv::hybrid::PushRegistration>*>(ctx));
  if (status == NV_MOD_OK && token.ptr == nullptr) status = NV_MOD_IO_ERROR;
  state->finish(status, status == NV_MOD_OK ? apns(*owned(token), sandbox) : nv::hybrid::PushRegistration{});
}

}  // namespace

AppleNotificationsHost::AppleNotificationsHost() = default;

AppleNotificationsHost::~AppleNotificationsHost() {
  events_.set_event_sink(NvDirectEventSink{nullptr, nullptr});
  NvNotificationsAppleHost* raw = nullptr;
  std::shared_ptr<nv::host::CancelTracker> tracker;
  {
    std::lock_guard<std::mutex> lock(raw_mu_);
    destroyed_ = true;
    raw = raw_.exchange(nullptr, std::memory_order_acq_rel);
    tracker = cancel_tracker_;
  }
  if (tracker) tracker->mark_destroyed();
  if (raw != nullptr) {
    // Blocks until in-flight core callbacks return before `events_` is destroyed.
    nv_notifications_apple_destroy(raw);
  }
}

NvNotificationsAppleHost* AppleNotificationsHost::ensure_raw() noexcept {
  if (NvNotificationsAppleHost* existing = raw_.load(std::memory_order_acquire);
      existing != nullptr) {
    return existing;
  }
  std::lock_guard<std::mutex> lock(raw_mu_);
  if (NvNotificationsAppleHost* existing = raw_.load(std::memory_order_relaxed);
      existing != nullptr) {
    return existing;
  }
  if (destroyed_) return nullptr;
  const NvNotificationsAppleCallbacks callbacks{&events_, &on_apple_event, &on_apple_push_token,
                                                &on_apple_push_message};
  NvNotificationsAppleHost* created = nv_notifications_apple_create(&callbacks);
  raw_.store(created, std::memory_order_release);
  return created;
}

std::shared_ptr<nv::host::CancelTracker> AppleNotificationsHost::ensure_cancel_tracker() {
  std::lock_guard<std::mutex> lock(raw_mu_);
  if (!cancel_tracker_) cancel_tracker_ = std::make_shared<nv::host::CancelTracker>();
  return cancel_tracker_;
}

bool AppleNotificationsHost::is_bundled() noexcept {
  return nv_notifications_apple_is_bundled() != 0u;
}

void AppleNotificationsHost::set_event_sink(NvDirectEventSink sink) noexcept {
  events_.set_event_sink(sink);
  // Apple discards cold-launch notification taps unless `UNUserNotificationCenter.delegate` is
  // assigned before `applicationDidFinishLaunching:` returns. In a bundled app, materialize the
  // core (installing the delegate and replaying cold-buffered taps to `sink`); keep unbundled CLI
  // runs/tests lazy and crash-free.
  if (sink.emit_fn != nullptr && is_bundled()) {
    (void)ensure_raw();
  }
}

nv::hybrid::NotificationsCapabilities AppleNotificationsHost::capabilities(NvSurfaceToken /*surface*/) {
  (void)ensure_raw();
  NvNotificationsAppleCapabilities raw{};
  nv_notifications_apple_capabilities(&raw);
  nv::hybrid::NotificationsCapabilities caps{};
  caps.supportsScheduling = raw.supports_scheduling != 0u;
  caps.supportsRepeatingSchedule = raw.supports_repeating_schedule != 0u;
  caps.supportsActionButtons = raw.supports_action_buttons != 0u;
  caps.supportsInlineReply = raw.supports_inline_reply != 0u;
  caps.supportsAttachments = raw.supports_attachments != 0u;
  caps.supportsAppBadge = raw.supports_app_badge != 0u;
  caps.supportsRemotePush = raw.supports_remote_push != 0u;
  caps.supportsSilentPush = raw.supports_silent_push != 0u;
  caps.supportsForegroundPolicy = raw.supports_foreground_policy != 0u;
  caps.maxActions = raw.max_actions;
  caps.maxAttachments = raw.max_attachments;
  caps.pushTransport = raw.push_transport == NV_NOTIFICATIONS_PUSH_TRANSPORT_APNS
                           ? nv::hybrid::PushTransportKind::Apns
                           : nv::hybrid::PushTransportKind::None;
  caps.liveSurface = nv::hybrid::is_valid_LiveSurfaceKind(raw.live_surface)
                         ? static_cast<nv::hybrid::LiveSurfaceKind>(raw.live_surface)
                         : nv::hybrid::LiveSurfaceKind::None;
  caps.supportsLivePromoted = raw.supports_live_promoted != 0u;
  caps.supportsLiveProgress = raw.supports_live_progress != 0u;
  caps.supportsLiveTimer = raw.supports_live_timer != 0u;
  return caps;
}

nv::hybrid::NotificationPermission AppleNotificationsHost::checkPermission(NvSurfaceToken /*surface*/) {
  uint8_t perm_raw = 0u;
  throw_if_status_error(nv_notifications_apple_check_permission(ensure_raw(), &perm_raw),
                        "Apple notifications check_permission failed");
  return nv::hybrid::decode_NotificationPermission(perm_raw);
}

void AppleNotificationsHost::requestPermission(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    std::function<void(int32_t, nv::hybrid::NotificationPermission)> on_done) {
  if (auto state = track(ensure_cancel_tracker(), request_id, std::move(on_done))) {
    track_seq(request_id,
              nv_notifications_apple_request_permission(ensure_raw(), &on_apple_perm_done,
                                                        state.release()));
  }
}

void AppleNotificationsHost::scheduleOrShow(NvSurfaceToken /*surface*/,
                                            const nv::hybrid::NotificationRequest& request) {
  // The shared core validates and sanitizes every field.
  std::vector<NvNotificationsAppleAction> actions;
  for (const auto& a : request.actions) {
    actions.push_back({slice(a.id), slice(a.label), opt_slice(a.inputPlaceholder), opt_slice(a.submitLabel),
                       static_cast<uint8_t>(a.kind), static_cast<uint8_t>(a.destructive),
                       static_cast<uint8_t>(a.foreground)});
  }
  std::vector<NvNotificationsAppleAttachment> attachments;
  for (const auto& a : request.attachments) {
    attachments.push_back({slice(a.uri), opt_slice(a.mimeType), static_cast<uint8_t>(a.kind)});
  }
  std::vector<NvNotificationsAppleDataEntry> data;
  for (const auto& e : request.data) data.push_back({slice(e.key), slice(e.value)});

  NvNotificationsAppleShowRequest c_req{};
  c_req.id = slice(request.id);
  c_req.title = slice(request.title);
  c_req.body = slice(request.body);
  c_req.subtitle = opt_slice(request.subtitle);
  c_req.tag = opt_slice(request.tag);
  c_req.channel_id = opt_slice(request.channelId);
  c_req.url = opt_slice(request.url);
  c_req.actions = actions.data();
  c_req.action_count = actions.size();
  c_req.attachments = attachments.data();
  c_req.attachment_count = attachments.size();
  c_req.data = data.data();
  c_req.data_count = data.size();
  if (request.trigger.has_value()) {
    const auto& t = *request.trigger;
    c_req.trigger = {t.valueI64, static_cast<uint8_t>(t.kind), t.hour, t.minute, t.weekday,
                     static_cast<uint8_t>(t.repeats)};
  }
  c_req.badge = request.badge.value_or(0u);
  c_req.has_badge = request.badge.has_value() ? 1u : 0u;
  c_req.urgency = static_cast<uint8_t>(request.urgency);
  c_req.silent = request.silent ? 1u : 0u;
  NvNotificationsAppleLive c_live{};
  if (request.live.has_value()) {
    const auto& lv = *request.live;
    c_live.rev = lv.rev;
    c_live.compact_label = opt_slice(lv.compactLabel);
    c_live.phase = static_cast<uint8_t>(lv.phase);
    if (lv.progress.has_value()) {
      c_live.has_progress = 1u;
      c_live.progress_indeterminate = lv.progress->value.has_value() ? 0u : 1u;
      c_live.progress_value = lv.progress->value.value_or(0.0f);
      c_live.has_accent = lv.progress->accentRgba.has_value() ? 1u : 0u;
      c_live.accent_rgba = lv.progress->accentRgba.value_or(0u);
    }
    if (lv.timer.has_value()) {
      c_live.has_timer = 1u;
      c_live.timer_target_unix_ms = lv.timer->targetUnixMs;
      c_live.timer_count_down = lv.timer->countDown ? 1u : 0u;
    }
    if (lv.dismissAfterEpochS.has_value()) {
      c_live.has_dismiss_after = 1u;
      c_live.dismiss_after_epoch_s = *lv.dismissAfterEpochS;
    }
    if (lv.staleAfterEpochS.has_value()) {
      c_live.has_stale_after = 1u;
      c_live.stale_after_epoch_s = *lv.staleAfterEpochS;
    }
    c_req.live = &c_live;
  }
  throw_if_status_error(nv_notifications_apple_show(ensure_raw(), &c_req),
                        "Apple notifications schedule_or_show failed");
}

void AppleNotificationsHost::cancelNotification(NvSurfaceToken /*surface*/, std::string_view id) {
  throw_if_status_error(
      nv_notifications_apple_cancel(ensure_raw(), reinterpret_cast<const uint8_t*>(id.data()),
                                    id.size()),
      "Apple notifications cancel_notification failed");
}

void AppleNotificationsHost::cancelAll(NvSurfaceToken /*surface*/) {
  throw_if_status_error(nv_notifications_apple_cancel_all(ensure_raw()),
                        "Apple notifications cancel_all failed");
}

void AppleNotificationsHost::cancelAllPackage(NvSurfaceToken surface) {
  cancelAll(surface);
}

std::vector<nv::hybrid::PendingNotificationInfo> AppleNotificationsHost::listPending(
    NvSurfaceToken /*surface*/) {
  nv::notifications_detail::PendingList out;
  const int32_t rc = nv_notifications_apple_list_pending(
      ensure_raw(),
      [](void* ctx, const NvNotificationsApplePending* p) {
        nv::notifications_detail::append_pending(ctx, [p] {
          nv::hybrid::PendingNotificationInfo info{};
          info.id = owned(p->id).value_or("");
          info.title = owned(p->title).value_or("");
          info.channelId = owned(p->channel_id);
          if (p->next_fire_unix_ms >= 0) info.nextFireUnixMs = p->next_fire_unix_ms;
          info.repeats = p->repeats != 0u;
          return info;
        });
      },
      &out);
  throw_if_status_error(rc, "Apple notifications list_pending failed");
  return out;
}

std::vector<std::string> AppleNotificationsHost::listDelivered(NvSurfaceToken /*surface*/) {
  std::vector<std::string> out;
  const int32_t rc = nv_notifications_apple_list_delivered(
      ensure_raw(),
      [](void* ctx, NvNotificationsAppleStr id) {
        try {
          static_cast<std::vector<std::string>*>(ctx)->push_back(owned(id).value_or(""));
        } catch (...) {
        }
      },
      &out);
  throw_if_status_error(rc, "Apple notifications list_delivered failed");
  return out;
}

void AppleNotificationsHost::upsertChannel(NvSurfaceToken /*surface*/,
                                           const nv::hybrid::NotificationChannelSpec& channel) {
  (void)nv::notifications_detail::sanitize_channel_spec(channel);  // invalid input: INVALID_ARG
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "upsert_channel unsupported on Apple");
}

void AppleNotificationsHost::deleteChannel(NvSurfaceToken /*surface*/, std::string_view channelId) {
  nv::notifications_detail::validate_channel_id(channelId);
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "delete_channel unsupported on Apple");
}

void AppleNotificationsHost::setBadgeCount(NvSurfaceToken /*surface*/,
                                           const std::optional<uint32_t>& count) {
  throw_if_status_error(
      nv_notifications_apple_set_badge_count(ensure_raw(), count.has_value() ? 1u : 0u,
                                             count.value_or(0u)),
      "Apple notifications set_badge_count failed");
}

void AppleNotificationsHost::setForegroundPresentation(NvSurfaceToken /*surface*/,
                                                       const nv::hybrid::ForegroundPresentation& policy) {
  const uint8_t flags = (policy.showBanner ? NV_NOTIFICATIONS_FG_BANNER : 0u) |
                        (policy.playSound ? NV_NOTIFICATIONS_FG_SOUND : 0u) |
                        (policy.updateBadge ? NV_NOTIFICATIONS_FG_BADGE : 0u) |
                        (policy.addToList ? NV_NOTIFICATIONS_FG_LIST : 0u);
  throw_if_status_error(nv_notifications_apple_set_foreground_presentation(ensure_raw(), flags),
                        "Apple notifications set_foreground_presentation failed");
}

void AppleNotificationsHost::registerPush(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    const nv::hybrid::PushRegisterConfig& config,
    std::function<void(int32_t, nv::hybrid::PushRegistration)> on_done) {
  const NvNotificationsAppleStr vapid = opt_slice(config.vapidPublicKey);
  const NvNotificationsAppleStr sw = opt_slice(config.serviceWorkerPath);
  if (nv_notif_validate_push_register_config(vapid.ptr, vapid.len, sw.ptr, sw.len) == 0) {
    if (on_done) on_done(NV_MOD_INVALID_ARG, nv::hybrid::PushRegistration{});
    return;
  }
  if (auto state = track(ensure_cancel_tracker(), request_id, std::move(on_done))) {
    track_seq(request_id,
              nv_notifications_apple_register_push(ensure_raw(),
                                                   config.requestProvisional ? 1u : 0u,
                                                   &on_apple_register_done, state.release()));
  }
}

void AppleNotificationsHost::unregisterPush(NvSurfaceToken /*surface*/,
                                            uint64_t /*request_id*/,
                                            std::function<void(int32_t)> on_done) {
  const int32_t rc = nv_notifications_apple_unregister_push(ensure_raw());
  if (rc == NV_MOD_OK) events_.clear_registration();
  if (on_done) on_done(rc);
}

std::optional<nv::hybrid::PushRegistration> AppleNotificationsHost::currentPushRegistration(
    NvSurfaceToken /*surface*/) {
  (void)ensure_raw();
  return events_.registration();
}

std::vector<nv::hybrid::NotificationEventRecord> AppleNotificationsHost::pollEvents(
    NvSurfaceToken /*surface*/) {
  (void)ensure_raw();
  return events_.drain();
}

std::vector<nv::hybrid::PushMessageRecord> AppleNotificationsHost::pollPushMessages(
    NvSurfaceToken /*surface*/) {
  (void)ensure_raw();
  return events_.drain_push();
}

void AppleNotificationsHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) {
  ensure_cancel_tracker()->cancel(request_id);
  NvNotificationsAppleHost* raw = raw_.load(std::memory_order_acquire);
  if (raw == nullptr) return;
  std::vector<uint64_t> seqs;
  {
    std::lock_guard<std::mutex> lock(seq_mu_);
    for (const auto& [id, seq] : core_seqs_) {
      if (id == request_id) seqs.push_back(seq);
    }
    std::erase_if(core_seqs_, [request_id](const auto& e) { return e.first == request_id; });
  }
  // Frees the core's pending node now; the suppressed completion releases its state.
  for (uint64_t seq : seqs) nv_notifications_apple_cancel_request(raw, seq);
}

void AppleNotificationsHost::track_seq(uint64_t request_id, uint64_t seq) {
  if (seq == 0u) return;
  std::lock_guard<std::mutex> lock(seq_mu_);
  if (core_seqs_.size() >= 256u) core_seqs_.erase(core_seqs_.begin());
  core_seqs_.emplace_back(request_id, seq);
}

namespace {
struct NotificationsAppleAutoRegister {
  NotificationsAppleAutoRegister() {
    auto shared_host = std::make_shared<std::shared_ptr<AppleNotificationsHost>>();
    auto shared_mu = std::make_shared<std::mutex>();
    auto ensure_host = [shared_host, shared_mu]() -> std::shared_ptr<AppleNotificationsHost> {
      std::lock_guard<std::mutex> lock(*shared_mu);
      if (!*shared_host) *shared_host = std::make_shared<AppleNotificationsHost>();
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
const NotificationsAppleAutoRegister g_notifications_apple_autoregister{};
}  // namespace

}  // namespace nv::notifications::apple

extern "C" void nv_notifications_apple_autoregister_anchor() noexcept {}
