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

namespace {

using nv::notifications_detail::bytes_or_null;
using nv::notifications_detail::PendingEventRing;
using nv::notifications_detail::PermCancelTracker;
using nv::notifications_detail::sanitize_show_request;
using nv::notifications_detail::throw_if_status_error;
using nv::notifications_detail::validate_id;

void on_apple_event(void* ctx, uint8_t kind, const uint8_t* id, size_t id_len,
                    uint32_t action_index) {
  if (ctx == nullptr) return;
  auto* ring = static_cast<PendingEventRing*>(ctx);
  ring->push(kind, id, id_len, action_index, NV_NOTIFICATIONS_NO_ACTION_INDEX);
}

struct PermCallbackState {
  uint64_t request_id = 0u;
  std::shared_ptr<PermCancelTracker> tracker;
  std::shared_ptr<std::atomic<bool>> cancelled;
  std::function<void(int32_t, nv::hybrid::NotificationPermission)> on_done;
};

void on_apple_perm_done(void* ctx, int32_t status, uint8_t perm_raw) {
  if (ctx == nullptr) return;
  std::unique_ptr<PermCallbackState> state(static_cast<PermCallbackState*>(ctx));
  if (state->tracker->finish_and_check_suppressed(state->request_id, state->cancelled)) {
    return;
  }
  const auto perm = nv::hybrid::is_valid_NotificationPermission(perm_raw)
                        ? static_cast<nv::hybrid::NotificationPermission>(perm_raw)
                        : nv::hybrid::NotificationPermission::NotDetermined;
  try {
    if (state->on_done) {
      state->on_done(status, perm);
    }
  } catch (...) {
  }
}

}  // namespace

AppleNotificationsHost::AppleNotificationsHost()
    : cancel_tracker_(std::make_shared<PermCancelTracker>()) {
  raw_ = nv_notifications_apple_create(&on_apple_event, &events_);
}

AppleNotificationsHost::~AppleNotificationsHost() {
  events_.set_event_sink(NvDirectEventSink{nullptr, nullptr});
  cancel_tracker_->mark_destroyed();
  if (raw_ != nullptr) {
    // Blocks until all in-flight delegate callbacks return before `events_` is destroyed.
    nv_notifications_apple_destroy(raw_);
    raw_ = nullptr;
  }
}

bool AppleNotificationsHost::is_bundled() noexcept {
  return nv_notifications_apple_is_bundled() != 0u;
}

nv::hybrid::NotificationsCapabilities AppleNotificationsHost::capabilities(
    NvSurfaceToken /*surface*/) {
  nv::hybrid::NotificationsCapabilities caps{};
  caps.supportsActionButtons = true;
  caps.maxActions = static_cast<uint8_t>(NV_MAX_NOTIFICATION_ACTIONS);
  caps.pushTransport = nv::hybrid::PushTransportKind::Apns;
  return caps;
}

nv::hybrid::NotificationPermission AppleNotificationsHost::checkPermission(
    NvSurfaceToken /*surface*/) {
  uint8_t perm_raw = 0u;
  const int32_t rc = nv_notifications_apple_check_permission(raw_, &perm_raw);
  throw_if_status_error(rc, "Apple notifications check_permission failed");
  return nv::hybrid::decode_NotificationPermission(perm_raw);
}

void AppleNotificationsHost::requestPermission(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    std::function<void(int32_t, nv::hybrid::NotificationPermission)> on_done) {
  auto flag = cancel_tracker_->register_or_suppress(request_id);
  if (!flag) return;
  auto state = std::make_unique<PermCallbackState>();
  state->request_id = request_id;
  state->tracker = cancel_tracker_;
  state->cancelled = std::move(flag);
  state->on_done = std::move(on_done);
  nv_notifications_apple_request_permission(raw_, &on_apple_perm_done, state.release());
}

void AppleNotificationsHost::scheduleOrShow(NvSurfaceToken /*surface*/,
                                            const nv::hybrid::NotificationRequest& request) {
  const auto clean = sanitize_show_request(request);
  const std::string_view subtitle_sv =
      clean.subtitle.has_value() ? std::string_view(*clean.subtitle) : std::string_view{};
  const std::string_view tag_sv =
      clean.tag.has_value() ? std::string_view(*clean.tag) : std::string_view{};

  NvNotificationsAppleShowRequest c_req{};
  c_req.id = bytes_or_null(clean.id);
  c_req.id_len = clean.id.size();
  c_req.title = bytes_or_null(clean.title);
  c_req.title_len = clean.title.size();
  c_req.body = bytes_or_null(clean.body);
  c_req.body_len = clean.body.size();
  c_req.subtitle = bytes_or_null(subtitle_sv);
  c_req.subtitle_len = subtitle_sv.size();
  c_req.tag = bytes_or_null(tag_sv);
  c_req.tag_len = tag_sv.size();
  c_req.urgency = static_cast<uint8_t>(request.urgency);
  c_req.silent = request.silent ? 1u : 0u;
  c_req.action_ptrs = clean.actions.count > 0u ? clean.actions.ptrs.data() : nullptr;
  c_req.action_lens = clean.actions.count > 0u ? clean.actions.lens.data() : nullptr;
  c_req.action_count = clean.actions.count;

  const int32_t rc = nv_notifications_apple_show(raw_, &c_req);
  throw_if_status_error(rc, "Apple notifications schedule_or_show failed");
}

void AppleNotificationsHost::cancelNotification(NvSurfaceToken /*surface*/, std::string_view id) {
  validate_id(id);
  const int32_t rc = nv_notifications_apple_cancel(raw_, bytes_or_null(id), id.size());
  throw_if_status_error(rc, "Apple notifications cancel_notification failed");
}

void AppleNotificationsHost::cancelAll(NvSurfaceToken /*surface*/) {
  const int32_t rc = nv_notifications_apple_cancel_all(raw_);
  throw_if_status_error(rc, "Apple notifications cancel_all failed");
}

std::vector<nv::hybrid::PendingNotificationInfo> AppleNotificationsHost::listPending(
    NvSurfaceToken /*surface*/) {
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "list_pending not yet wired on Apple C++ host");
}

std::vector<std::string> AppleNotificationsHost::listDelivered(NvSurfaceToken /*surface*/) {
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "list_delivered not yet wired on Apple C++ host");
}

void AppleNotificationsHost::upsertChannel(
    NvSurfaceToken /*surface*/,
    const nv::hybrid::NotificationChannelSpec& /*channel*/) {
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "upsert_channel unsupported on Apple");
}

void AppleNotificationsHost::deleteChannel(NvSurfaceToken /*surface*/,
                                           std::string_view /*channelId*/) {
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "delete_channel unsupported on Apple");
}

void AppleNotificationsHost::setBadgeCount(NvSurfaceToken /*surface*/,
                                           const std::optional<uint32_t>& /*count*/) {
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "set_badge_count not yet wired on Apple C++ host");
}

void AppleNotificationsHost::setForegroundPresentation(
    NvSurfaceToken /*surface*/,
    const nv::hybrid::ForegroundPresentation& /*policy*/) {
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED,
                              "set_foreground_presentation not yet wired on Apple C++ host");
}

void AppleNotificationsHost::registerPush(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    const nv::hybrid::PushRegisterConfig& /*config*/,
    std::function<void(int32_t, nv::hybrid::PushRegistration)> on_done) {
  if (on_done) on_done(NV_MOD_UNSUPPORTED, nv::hybrid::PushRegistration{});
}

void AppleNotificationsHost::unregisterPush(NvSurfaceToken /*surface*/,
                                            uint64_t /*request_id*/,
                                            std::function<void(int32_t)> on_done) {
  if (on_done) on_done(NV_MOD_UNSUPPORTED);
}

std::optional<nv::hybrid::PushRegistration> AppleNotificationsHost::currentPushRegistration(
    NvSurfaceToken /*surface*/) {
  return std::nullopt;
}

std::vector<nv::hybrid::NotificationEventRecord> AppleNotificationsHost::pollEvents(
    NvSurfaceToken /*surface*/) {
  return events_.drain();
}

std::vector<nv::hybrid::PushMessageRecord> AppleNotificationsHost::pollPushMessages(
    NvSurfaceToken /*surface*/) {
  return {};
}

void AppleNotificationsHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) {
  cancel_tracker_->cancel(request_id);
}

}  // namespace nv::notifications::apple
