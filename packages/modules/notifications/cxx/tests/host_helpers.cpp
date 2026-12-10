#include <nv/notifications/apple/host.h>
#include <nv/notifications/host_helpers.hpp>

#include <atomic>
#include <cassert>
#include <chrono>
#include <condition_variable>
#include <cstdio>
#include <memory>
#include <mutex>
#include <string>
#include <thread>

int main() {
  using namespace nv::notifications_detail;
  using namespace nv::hybrid;

  // 1. validate_id, sanitize_show_request, and full contract.rs validation/sanitization parity.
  auto expect_invalid = [](auto fn) {
    bool threw = false;
    try {
      fn();
    } catch (const nv::host::DirectError& e) {
      threw = (e.code() == NV_MOD_INVALID_ARG);
    }
    assert(threw);
  };

  expect_invalid([] { validate_id(""); });
  expect_invalid([] { validate_id(std::string(NV_MAX_NOTIFICATION_ID_BYTES + 1u, 'a')); });
  expect_invalid([] { validate_id("has space"); });
  expect_invalid([] { validate_id("ctrl\x07id"); });
  expect_invalid([] { validate_id("bidi\xE2\x80\xAEid"); });       // U+202E RLO
  expect_invalid([] { validate_id("zw\xE2\x80\x8Bid"); });         // U+200B ZWSP
  expect_invalid([] { validate_id(std::string("nul\0id", 6u)); }); // embedded NUL
  expect_invalid([] { validate_id("\xC0\xAF"); });                 // overlong UTF-8
  expect_invalid([] { validate_id("\xED\xA0\x80"); });             // UTF-16 surrogate
  validate_id(std::string(NV_MAX_NOTIFICATION_ID_BYTES, 'z'));

  // Full request sanitization & policy byte caps.
  NotificationRequest dirty{};
  dirty.id = "clean-id";
  dirty.title = std::string("Hi\x07\xE2\x80\xAEWorld");
  dirty.body = std::string("Line1\n\tLine2\x01\xE2\x81\xA6!");
  dirty.subtitle = std::string("   \xE2\x80\x8B  "); // blank/invisible -> normalized to nullopt
  dirty.tag = std::string("group-1");
  auto make_action = [](std::string id, std::string label) {
    NotificationAction a{};
    a.id = std::move(id);
    a.label = std::move(label);
    a.kind = NotificationActionKind::Button;
    a.foreground = true;
    return a;
  };
  dirty.actions = {make_action("go", std::string("Go\x08Now"))};
  const auto sanitized = sanitize_show_request(dirty);
  assert(sanitized.title == "HiWorld");
  assert(sanitized.body == "Line1\n\tLine2!");
  assert(!sanitized.subtitle.has_value());
  assert(sanitized.tag.has_value() && *sanitized.tag == "group-1");
  assert(sanitized.action_labels.size() == 1u && sanitized.action_labels[0] == "GoNow");

  // Reject oversized title/body/subtitle/tag/actionLabel and empty optional tag.
  auto base_req = [] {
    NotificationRequest r{};
    r.id = "ok-1";
    r.title = "Hello";
    r.body = "Body";
    return r;
  };
  expect_invalid([&] { auto r = base_req(); r.title = std::string(NV_MAX_NOTIFICATION_TITLE_BYTES + 1u, 't'); (void)sanitize_show_request(r); });
  expect_invalid([&] { auto r = base_req(); r.title = "  \xE2\x80\x8B  "; (void)sanitize_show_request(r); });
  expect_invalid([&] { auto r = base_req(); r.body = std::string(NV_MAX_NOTIFICATION_BODY_BYTES + 1u, 'b'); (void)sanitize_show_request(r); });
  expect_invalid([&] { auto r = base_req(); r.body = std::string("a\0b", 3u); (void)sanitize_show_request(r); });
  expect_invalid([&] { auto r = base_req(); r.subtitle = std::string(NV_MAX_NOTIFICATION_SUBTITLE_BYTES + 1u, 's'); (void)sanitize_show_request(r); });
  expect_invalid([&] { auto r = base_req(); r.tag = ""; (void)sanitize_show_request(r); });
  expect_invalid([&] { auto r = base_req(); r.tag = std::string(NV_MAX_NOTIFICATION_TAG_BYTES + 1u, 'g'); (void)sanitize_show_request(r); });
  expect_invalid([&] {
    auto r = base_req();
    for (size_t i = 0; i <= NV_MAX_NOTIFICATION_ACTIONS; ++i) {
      r.actions.push_back(make_action("a" + std::to_string(i), "X"));
    }
    (void)sanitize_show_request(r);
  });
  expect_invalid([&] {
    auto r = base_req();
    r.actions = {make_action("a", std::string(NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES + 1u, 'a'))};
    (void)sanitize_show_request(r);
  });
  expect_invalid([&] {
    auto r = base_req();
    r.actions = {make_action("a", "   ")};
    (void)sanitize_show_request(r);
  });

  std::vector<std::string> ok_labels(NV_MAX_NOTIFICATION_ACTIONS, "Act");
  auto pack = ActionSlicePack::pack(ok_labels);
  assert(pack.count == NV_MAX_NOTIFICATION_ACTIONS);
  assert(pack.lens[0] == 3u && pack.ptrs[0] != nullptr);

  // 2. PendingEventRing FIFO overflow eviction + ingress validation + Dismissed actionIndex clamping.
  PendingEventRing ring;
  assert(ring.drain().empty());
  for (uint32_t i = 0u; i < NV_MAX_NOTIFICATION_PENDING_EVENTS + 5u; ++i) {
    std::string id = "ev-" + std::to_string(i);
    ring.push(static_cast<uint8_t>(NotificationEventKind::Clicked),
              reinterpret_cast<const uint8_t*>(id.data()), id.size(),
              (i % 2u == 0u) ? 0xFFFFFFFFu : (i % NV_MAX_NOTIFICATION_ACTIONS), 0xFFFFFFFFu);
  }
  auto drained = ring.drain();
  assert(drained.size() == NV_MAX_NOTIFICATION_PENDING_EVENTS);
  assert(drained.front().id == "ev-5");
  assert(drained.front().actionIndex.has_value() && *drained.front().actionIndex == (5u % NV_MAX_NOTIFICATION_ACTIONS));
  assert(drained.back().id == "ev-" + std::to_string(NV_MAX_NOTIFICATION_PENDING_EVENTS + 4u));
  assert(ring.drain().empty());

  // Invalid OS event IDs rejected on ingress; Dismissed clamps actionIndex to nullopt.
  const std::string bad_id = "bad id";
  const std::string valid_dismiss = "valid-dismiss";
  ring.push(static_cast<uint8_t>(NotificationEventKind::Clicked),
            reinterpret_cast<const uint8_t*>(bad_id.data()), bad_id.size(), 0u, 0xFFFFFFFFu);
  ring.push(static_cast<uint8_t>(NotificationEventKind::Dismissed),
            reinterpret_cast<const uint8_t*>(valid_dismiss.data()), valid_dismiss.size(), 1u, 0xFFFFFFFFu);
  auto filtered = ring.drain();
  assert(filtered.size() == 1u);
  assert(filtered[0].id == valid_dismiss && !filtered[0].actionIndex.has_value());

  // 2b. PendingEventRing concurrent set_event_sink(null) drain barrier (ASan/UBSan UAF stress).
  for (int iter = 0; iter < 16; ++iter) {
    struct HeapSinkCtx {
      std::mutex mu;
      std::condition_variable cv;
      bool entered = false;
      bool release = false;
      std::atomic<int> emits{0};
    };
    auto ctx = std::make_unique<HeapSinkCtx>();
    auto blocking_cb = +[](void* raw, NvSurfaceToken, NvHostServiceId, uint32_t, uint32_t,
                           const uint8_t*, size_t) -> int32_t {
      auto* c = static_cast<HeapSinkCtx*>(raw);
      {
        std::unique_lock<std::mutex> lk(c->mu);
        c->entered = true;
        c->cv.notify_all();
        c->cv.wait(lk, [&] { return c->release; });
      }
      c->emits.fetch_add(1, std::memory_order_acq_rel);
      return NV_MOD_OK;
    };
    ring.set_event_sink(NvDirectEventSink{ctx.get(), blocking_cb});
    const std::string eid = "drain-ev";
    std::thread emitter([&] {
      ring.push(static_cast<uint8_t>(NotificationEventKind::Clicked),
                reinterpret_cast<const uint8_t*>(eid.data()), eid.size(), 0u, 0xFFFFFFFFu);
    });
    {
      std::unique_lock<std::mutex> lk(ctx->mu);
      ctx->cv.wait(lk, [&] { return ctx->entered; });
    }
    std::atomic<bool> cleared{false};
    std::thread clearer([&] {
      ring.set_event_sink(NvDirectEventSink{nullptr, nullptr});
      cleared.store(true, std::memory_order_release);
    });
    std::this_thread::sleep_for(std::chrono::milliseconds(5));
    assert(!cleared.load(std::memory_order_acquire));
    {
      std::lock_guard<std::mutex> lk(ctx->mu);
      ctx->release = true;
      ctx->cv.notify_all();
    }
    clearer.join();
    // Free `ctx` immediately after `set_event_sink(null)` returns — ASan catches any UAF.
    assert(ctx->emits.load(std::memory_order_acquire) == 1);
    ctx.reset();
    emitter.join();
    (void)ring.drain();
  }

  // 2c. Re-entrant set_event_sink(null) inside emit_fn does not self-deadlock.
  struct ReentrantCtx {
    PendingEventRing* ring = nullptr;
    int calls = 0;
  } rctx{&ring, 0};
  auto reentrant_cb = +[](void* raw, NvSurfaceToken, NvHostServiceId, uint32_t, uint32_t,
                          const uint8_t*, size_t) -> int32_t {
    auto* c = static_cast<ReentrantCtx*>(raw);
    c->calls += 1;
    c->ring->set_event_sink(NvDirectEventSink{nullptr, nullptr});
    return NV_MOD_OK;
  };
  ring.set_event_sink(NvDirectEventSink{&rctx, reentrant_cb});
  const std::string re_id = "reentrant-1";
  ring.push(static_cast<uint8_t>(NotificationEventKind::Dismissed),
            reinterpret_cast<const uint8_t*>(re_id.data()), re_id.size(), 0xFFFFFFFFu, 0xFFFFFFFFu);
  ring.push(static_cast<uint8_t>(NotificationEventKind::Dismissed),
            reinterpret_cast<const uint8_t*>(re_id.data()), re_id.size(), 0xFFFFFFFFu, 0xFFFFFFFFu);
  assert(rctx.calls == 1);
  (void)ring.drain();

  // 3. PermCancelTracker active + tombstone + duplicate-id superseding + mark_destroyed.
  PermCancelTracker tracker;
  tracker.cancel(77u);
  assert(tracker.register_or_suppress(77u) == nullptr);
  auto tok = tracker.register_or_suppress(88u);
  assert(tok != nullptr);
  tracker.cancel(88u);
  assert(tracker.finish_and_check_suppressed(88u, tok));

  // Duplicate requestId supersedes and cancels prior token (P2-3).
  auto dup_first = tracker.register_or_suppress(95u);
  auto dup_second = tracker.register_or_suppress(95u);
  assert(dup_first != nullptr && dup_second != nullptr);
  assert(tracker.finish_and_check_suppressed(95u, dup_first));
  assert(!tracker.finish_and_check_suppressed(95u, dup_second));

  // run_sync_request_permission honors in-flight cancel() triggered during checkPermission (P1-5).
  struct CancellingSyncHost {
    PermCancelTracker* tr = nullptr;
    uint64_t cancel_id = 0u;
    NotificationPermission checkPermission(NvSurfaceToken) {
      if (tr != nullptr) tr->cancel(cancel_id);
      return NotificationPermission::Granted;
    }
  } sync_host{&tracker, 123u};
  bool sync_called = false;
  run_sync_request_permission(sync_host, tracker, NvSurfaceToken{1u, 1u}, 123u,
                              [&](int32_t, NotificationPermission) { sync_called = true; });
  assert(!sync_called);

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
