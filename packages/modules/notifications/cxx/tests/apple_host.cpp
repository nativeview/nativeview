// `AppleNotificationsHost` + `NotificationsHostRegistration` Direct-FFI ops table on an unbundled
// CLI process (no `UNUserNotificationCenter` access): every operation degrades predictably.
#undef NDEBUG  // `assert` is the check: keep it in every build type.
#include <nv/notifications/apple/host.h>

#include <cassert>
#include <cstdint>
#include <cstdio>

int main() {
  using namespace nv::hybrid;
  nv::notifications::apple::AppleNotificationsHost host;
  assert(!nv::notifications::apple::AppleNotificationsHost::is_bundled());
  auto noop_emit = +[](void*, NvSurfaceToken, NvHostServiceId, uint32_t, uint32_t,
                       const uint8_t*, size_t) noexcept -> int32_t { return NV_MOD_OK; };
  host.set_event_sink(NvDirectEventSink{nullptr, noop_emit});
  const NvSurfaceToken surface{1u, 1u};
  assert(host.checkPermission(surface) == NotificationPermission::NotDetermined);
  assert(host.pollEvents(surface).empty());
  host.set_event_sink(NvDirectEventSink{nullptr, nullptr});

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

  std::puts("nv_notifications_apple_host_test: ALL PASSED");
  return 0;
}
