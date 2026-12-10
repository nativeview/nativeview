#include <nv/notifications/windows/host.h>

#include "core.h"

namespace nv::notifications::windows {

static_assert(NV_NOTIFICATIONS_WIN_OK == NV_MOD_OK, "Windows notifications OK mismatch");
static_assert(NV_NOTIFICATIONS_WIN_UNSUPPORTED == NV_MOD_UNSUPPORTED,
              "Windows notifications UNSUPPORTED mismatch");
static_assert(NV_NOTIFICATIONS_WIN_PERMISSION_DENIED == NV_MOD_PERMISSION_DENIED,
              "Windows notifications PERMISSION_DENIED mismatch");
static_assert(NV_NOTIFICATIONS_WIN_INVALID_ARG == NV_MOD_INVALID_ARG,
              "Windows notifications INVALID_ARG mismatch");
static_assert(NV_NOTIFICATIONS_WIN_IO_ERROR == NV_MOD_IO_ERROR,
              "Windows notifications IO_ERROR mismatch");
static_assert(NV_NOTIFICATIONS_WIN_INTERNAL_ERROR == NV_MOD_INTERNAL_ERROR,
              "Windows notifications INTERNAL_ERROR mismatch");

namespace {

using nv::notifications_detail::bytes_or_null;
using nv::notifications_detail::PendingEventRing;
using nv::notifications_detail::sanitize_show_request;
using nv::notifications_detail::throw_if_status_error;
using nv::notifications_detail::validate_id;

void on_win_event(void* ctx, uint8_t kind, const uint8_t* id, size_t id_len,
                  uint32_t action_index) {
  if (ctx == nullptr) return;
  auto* ring = static_cast<PendingEventRing*>(ctx);
  ring->push(kind, id, id_len, action_index, NV_NOTIFICATIONS_WIN_NO_ACTION_INDEX);
}

}  // namespace

WindowsNotificationsHost::WindowsNotificationsHost() {
  raw_ = nv_notifications_win_create(&on_win_event, &events_);
}

WindowsNotificationsHost::~WindowsNotificationsHost() {
  events_.set_event_sink(NvDirectEventSink{nullptr, nullptr});
  cancel_tracker_.mark_destroyed();
  if (raw_ != nullptr) {
    nv_notifications_win_destroy(raw_);
    raw_ = nullptr;
  }
}

nv::hybrid::NotificationsCapabilities WindowsNotificationsHost::capabilities(
    NvSurfaceToken /*surface*/) {
  nv::hybrid::NotificationsCapabilities caps{};
  caps.pushTransport = nv::hybrid::PushTransportKind::None;
  return caps;
}

nv::hybrid::NotificationPermission WindowsNotificationsHost::checkPermission(
    NvSurfaceToken /*surface*/) {
  uint8_t perm_raw = 0u;
  const int32_t rc = nv_notifications_win_check_permission(raw_, &perm_raw);
  throw_if_status_error(rc, "Windows notifications check_permission failed");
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
  const std::string_view subtitle_sv =
      clean.subtitle.has_value() ? std::string_view(*clean.subtitle) : std::string_view{};
  const std::string_view tag_sv =
      clean.tag.has_value() ? std::string_view(*clean.tag) : std::string_view{};

  NvNotificationsWinShowRequest c_req{};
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
  c_req.action_count = clean.actions.count;

  const int32_t rc = nv_notifications_win_show(raw_, &c_req);
  throw_if_status_error(rc, "Windows notifications schedule_or_show failed");
}

void WindowsNotificationsHost::cancelNotification(NvSurfaceToken /*surface*/, std::string_view id) {
  validate_id(id);
  const int32_t rc = nv_notifications_win_cancel(raw_, bytes_or_null(id), id.size());
  throw_if_status_error(rc, "Windows notifications cancel_notification failed");
}

void WindowsNotificationsHost::cancelAll(NvSurfaceToken /*surface*/) {
  const int32_t rc = nv_notifications_win_cancel_all(raw_);
  throw_if_status_error(rc, "Windows notifications cancel_all failed");
}

std::vector<nv::hybrid::PendingNotificationInfo> WindowsNotificationsHost::listPending(
    NvSurfaceToken /*surface*/) {
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "list_pending not yet wired on Windows");
}

std::vector<std::string> WindowsNotificationsHost::listDelivered(NvSurfaceToken /*surface*/) {
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "list_delivered not yet wired on Windows");
}

void WindowsNotificationsHost::upsertChannel(
    NvSurfaceToken /*surface*/,
    const nv::hybrid::NotificationChannelSpec& /*channel*/) {
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "upsert_channel unsupported on Windows");
}

void WindowsNotificationsHost::deleteChannel(NvSurfaceToken /*surface*/,
                                             std::string_view /*channelId*/) {
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "delete_channel unsupported on Windows");
}

void WindowsNotificationsHost::setBadgeCount(NvSurfaceToken /*surface*/,
                                             const std::optional<uint32_t>& /*count*/) {
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "set_badge_count not yet wired on Windows");
}

void WindowsNotificationsHost::setForegroundPresentation(
    NvSurfaceToken /*surface*/,
    const nv::hybrid::ForegroundPresentation& /*policy*/) {
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED,
                              "set_foreground_presentation unsupported on Windows");
}

void WindowsNotificationsHost::registerPush(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    const nv::hybrid::PushRegisterConfig& /*config*/,
    std::function<void(int32_t, nv::hybrid::PushRegistration)> on_done) {
  if (on_done) on_done(NV_MOD_UNSUPPORTED, nv::hybrid::PushRegistration{});
}

void WindowsNotificationsHost::unregisterPush(NvSurfaceToken /*surface*/,
                                              uint64_t /*request_id*/,
                                              std::function<void(int32_t)> on_done) {
  if (on_done) on_done(NV_MOD_UNSUPPORTED);
}

std::optional<nv::hybrid::PushRegistration> WindowsNotificationsHost::currentPushRegistration(
    NvSurfaceToken /*surface*/) {
  return std::nullopt;
}

std::vector<nv::hybrid::NotificationEventRecord> WindowsNotificationsHost::pollEvents(
    NvSurfaceToken /*surface*/) {
  return events_.drain();
}

std::vector<nv::hybrid::PushMessageRecord> WindowsNotificationsHost::pollPushMessages(
    NvSurfaceToken /*surface*/) {
  return {};
}

void WindowsNotificationsHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) {
  cancel_tracker_.cancel(request_id);
}

}  // namespace nv::notifications::windows
