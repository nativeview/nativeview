#include <nv/notifications/apple/host.h>
#include <nv/notifications/host_helpers.hpp>

#include <cassert>
#include <cstdio>
#include <string>

int main() {
  using namespace nv::notifications_detail;
  using namespace nv::hybrid;

  // 1. validate_id & ActionSlicePack bounds.
  bool threw = false;
  try {
    validate_id("");
  } catch (const nv::host::DirectError& e) {
    threw = (e.code() == NV_MOD_INVALID_ARG);
  }
  assert(threw);

  threw = false;
  try {
    validate_id(std::string(NV_MAX_NOTIFICATION_ID_BYTES + 1u, 'a'));
  } catch (const nv::host::DirectError& e) {
    threw = (e.code() == NV_MOD_INVALID_ARG);
  }
  assert(threw);

  validate_id(std::string(NV_MAX_NOTIFICATION_ID_BYTES, 'z'));

  std::vector<std::string> ok_labels(NV_MAX_NOTIFICATION_ACTION_LABELS, "Act");
  auto pack = ActionSlicePack::pack(ok_labels);
  assert(pack.count == NV_MAX_NOTIFICATION_ACTION_LABELS);
  assert(pack.lens[0] == 3u && pack.ptrs[0] != nullptr);

  threw = false;
  try {
    std::vector<std::string> too_many(NV_MAX_NOTIFICATION_ACTION_LABELS + 1u, "X");
    (void)ActionSlicePack::pack(too_many);
  } catch (const nv::host::DirectError& e) {
    threw = (e.code() == NV_MOD_INVALID_ARG);
  }
  assert(threw);

  // 2. PendingEventRing FIFO overflow eviction at NV_MAX_NOTIFICATION_PENDING_EVENTS.
  PendingEventRing ring;
  assert(ring.drain().empty());
  for (uint32_t i = 0u; i < NV_MAX_NOTIFICATION_PENDING_EVENTS + 5u; ++i) {
    std::string id = "ev-" + std::to_string(i);
    ring.push(static_cast<uint8_t>(NotificationEventKind::Clicked),
              reinterpret_cast<const uint8_t*>(id.data()), id.size(),
              (i % 2u == 0u) ? 0xFFFFFFFFu : i, 0xFFFFFFFFu);
  }
  auto drained = ring.drain();
  assert(drained.size() == NV_MAX_NOTIFICATION_PENDING_EVENTS);
  assert(drained.front().id == "ev-5");
  assert(drained.front().actionIndex.has_value() && *drained.front().actionIndex == 5u);
  assert(drained.back().id == "ev-" + std::to_string(NV_MAX_NOTIFICATION_PENDING_EVENTS + 4u));
  assert(ring.drain().empty());

  // 2b. PendingEventRing push event sink emits clicked & dismissed while keeping FIFO drain intact.
  struct PushCapture {
    int clicked = 0;
    int dismissed = 0;
    std::string last_clicked_id;
    std::optional<uint32_t> last_action;
    std::string last_dismissed_id;
  } cap;
  auto emit_cb = +[](void* ctx, NvSurfaceToken, NvHostServiceId svc, uint32_t ev_id, uint32_t,
                     const uint8_t* ptr, size_t len) -> int32_t {
    if (svc != NV_MOD_NOTIFICATIONS_SERVICE_ID) return NV_MOD_INVALID_ARG;
    auto* c = static_cast<PushCapture*>(ctx);
    if (ev_id == NV_MOD_NOTIFICATIONS_EVENT_CLICKED) {
      nv::host::WireReader r(len ? std::span<const uint8_t>(ptr, len) : std::span<const uint8_t>{});
      auto ev = NotificationsClickedEvent::decode_wire(r);
      assert(r.require_end());
      c->clicked += 1;
      c->last_clicked_id = ev.id;
      c->last_action = ev.actionIndex;
    } else if (ev_id == NV_MOD_NOTIFICATIONS_EVENT_DISMISSED) {
      c->dismissed += 1;
      c->last_dismissed_id.assign(reinterpret_cast<const char*>(ptr), len);
    }
    return NV_MOD_OK;
  };
  ring.set_event_sink(NvDirectEventSink{&cap, emit_cb});
  const std::string click_id = "push-click-1";
  const std::string dismiss_id = "push-dismiss-1";
  ring.push(static_cast<uint8_t>(NotificationEventKind::Clicked),
            reinterpret_cast<const uint8_t*>(click_id.data()), click_id.size(), 2u, 0xFFFFFFFFu);
  ring.push(static_cast<uint8_t>(NotificationEventKind::Dismissed),
            reinterpret_cast<const uint8_t*>(dismiss_id.data()), dismiss_id.size(), 0xFFFFFFFFu,
            0xFFFFFFFFu);
  assert(cap.clicked == 1 && cap.last_clicked_id == click_id && cap.last_action == 2u);
  assert(cap.dismissed == 1 && cap.last_dismissed_id == dismiss_id);
  auto pushed_drained = ring.drain();
  assert(pushed_drained.size() == 2u);
  assert(pushed_drained[0].id == click_id && pushed_drained[0].actionIndex == 2u);
  assert(pushed_drained[1].id == dismiss_id && !pushed_drained[1].actionIndex.has_value());
  ring.set_event_sink(NvDirectEventSink{nullptr, nullptr});

  // 3. PermCancelTracker active + tombstone cancellation + mark_destroyed.
  PermCancelTracker tracker;
  tracker.cancel(77u);
  assert(tracker.register_or_suppress(77u) == nullptr);
  auto tok = tracker.register_or_suppress(88u);
  assert(tok != nullptr);
  tracker.cancel(88u);
  assert(tracker.finish_and_check_suppressed(88u, tok));

  auto tok2 = tracker.register_or_suppress(99u);
  assert(tok2 != nullptr);
  assert(!tracker.finish_and_check_suppressed(99u, tok2));

  tracker.mark_destroyed();
  assert(tracker.register_or_suppress(100u) == nullptr);

  // 4. AppleNotificationsHost + NotificationsHostRegistration Direct-FFI ops table on unbundled CLI.
  nv::notifications::apple::AppleNotificationsHost host;
  assert(!nv::notifications::apple::AppleNotificationsHost::is_bundled());
  const NvSurfaceToken surface{1u, 1u};
  assert(host.checkPermission(surface) == NotificationPermission::NotDetermined);
  assert(host.pollEvents(surface).empty());

  bool perm_called = false;
  int32_t perm_status = 0;
  host.requestPermission(surface, 1u, [&](int32_t status, NotificationPermission) {
    perm_called = true;
    perm_status = status;
  });
  assert(perm_called && perm_status == NV_MOD_UNSUPPORTED);

  bool cancelled_called = false;
  host.cancel(surface, 2u);
  host.requestPermission(surface, 2u, [&](int32_t, NotificationPermission) {
    cancelled_called = true;
  });
  assert(!cancelled_called);

  NotificationsHostRegistration reg(host);
  const auto* ops = reg.ops();
  assert(ops != nullptr);
  assert(ops->interface_id == NV_MOD_NOTIFICATIONS_SERVICE_ID);
  assert(ops->schema_hash == NV_MOD_NOTIFICATIONS_SCHEMA_HASH);
  uint8_t perm_out = 99u;
  assert(ops->check_permission(ops->host_ctx, surface, &perm_out) == NV_MOD_OK);
  assert(perm_out == static_cast<uint8_t>(NotificationPermission::NotDetermined));

  std::puts("nv_notifications_cxx_test: ALL PASSED");
  return 0;
}
