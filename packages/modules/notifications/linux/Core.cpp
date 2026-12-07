#include <nv/notifications/linux/host.h>

#include <nv/notifications/linux/core.h>

namespace nv::notifications::linux_host {

static_assert(NV_NOTIFICATIONS_LINUX_OK == NV_MOD_OK, "Linux notifications OK mismatch");
static_assert(NV_NOTIFICATIONS_LINUX_UNSUPPORTED == NV_MOD_UNSUPPORTED,
              "Linux notifications UNSUPPORTED mismatch");
static_assert(NV_NOTIFICATIONS_LINUX_PERMISSION_DENIED == NV_MOD_PERMISSION_DENIED,
              "Linux notifications PERMISSION_DENIED mismatch");
static_assert(NV_NOTIFICATIONS_LINUX_INVALID_ARG == NV_MOD_INVALID_ARG,
              "Linux notifications INVALID_ARG mismatch");
static_assert(NV_NOTIFICATIONS_LINUX_IO_ERROR == NV_MOD_IO_ERROR,
              "Linux notifications IO_ERROR mismatch");
static_assert(NV_NOTIFICATIONS_LINUX_INTERNAL_ERROR == NV_MOD_INTERNAL_ERROR,
              "Linux notifications INTERNAL_ERROR mismatch");

namespace {

using nv::notifications_detail::ActionSlicePack;
using nv::notifications_detail::bytes_or_null;
using nv::notifications_detail::PendingEventRing;
using nv::notifications_detail::throw_if_status_error;
using nv::notifications_detail::validate_id;

void on_linux_event(void* ctx, uint8_t kind, const uint8_t* id, size_t id_len,
                    uint32_t action_index) {
  if (ctx == nullptr) return;
  auto* ring = static_cast<PendingEventRing*>(ctx);
  ring->push(kind, id, id_len, action_index, NV_NOTIFICATIONS_LINUX_NO_ACTION_INDEX);
}

}  // namespace

LinuxNotificationsHost::LinuxNotificationsHost() {
  raw_ = nv_notifications_linux_create(&on_linux_event, &events_);
}

LinuxNotificationsHost::~LinuxNotificationsHost() {
  events_.set_event_sink(NvDirectEventSink{nullptr, nullptr});
  cancel_tracker_.mark_destroyed();
  if (raw_ != nullptr) {
    nv_notifications_linux_destroy(raw_);
    raw_ = nullptr;
  }
}

nv::hybrid::NotificationPermission LinuxNotificationsHost::checkPermission(
    NvSurfaceToken /*surface*/) {
  uint8_t perm_raw = 0u;
  const int32_t rc = nv_notifications_linux_check_permission(raw_, &perm_raw);
  throw_if_status_error(rc, "Linux notifications check_permission failed");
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
  validate_id(request.id);
  const auto actions = ActionSlicePack::pack(request.actionLabels);

  const std::string_view subtitle_sv =
      request.subtitle.has_value() ? std::string_view(*request.subtitle) : std::string_view{};
  const std::string_view tag_sv =
      request.tag.has_value() ? std::string_view(*request.tag) : std::string_view{};

  NvNotificationsLinuxShowRequest c_req{};
  c_req.id = bytes_or_null(request.id);
  c_req.id_len = request.id.size();
  c_req.title = bytes_or_null(request.title);
  c_req.title_len = request.title.size();
  c_req.body = bytes_or_null(request.body);
  c_req.body_len = request.body.size();
  c_req.subtitle = bytes_or_null(subtitle_sv);
  c_req.subtitle_len = subtitle_sv.size();
  c_req.tag = bytes_or_null(tag_sv);
  c_req.tag_len = tag_sv.size();
  c_req.urgency = static_cast<uint8_t>(request.urgency);
  c_req.silent = request.silent ? 1u : 0u;
  c_req.action_ptrs = actions.count > 0u ? actions.ptrs.data() : nullptr;
  c_req.action_lens = actions.count > 0u ? actions.lens.data() : nullptr;
  c_req.action_count = actions.count;

  const int32_t rc = nv_notifications_linux_show(raw_, &c_req);
  throw_if_status_error(rc, "Linux notifications schedule_or_show failed");
}

void LinuxNotificationsHost::cancelNotification(NvSurfaceToken /*surface*/, std::string_view id) {
  validate_id(id);
  const int32_t rc = nv_notifications_linux_cancel(raw_, bytes_or_null(id), id.size());
  throw_if_status_error(rc, "Linux notifications cancel_notification failed");
}

void LinuxNotificationsHost::cancelAll(NvSurfaceToken /*surface*/) {
  const int32_t rc = nv_notifications_linux_cancel_all(raw_);
  throw_if_status_error(rc, "Linux notifications cancel_all failed");
}

std::vector<nv::hybrid::NotificationEventRecord> LinuxNotificationsHost::pollEvents(
    NvSurfaceToken /*surface*/) {
  return events_.drain();
}

void LinuxNotificationsHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) {
  cancel_tracker_.cancel(request_id);
}

}  // namespace nv::notifications::linux_host
