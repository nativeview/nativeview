#include <nv/notifications/apple/host.h>
#include <nv/notifications/host_helpers.hpp>

#include <atomic>
#include <cassert>
#include <chrono>
#include <condition_variable>
#include <cstdio>
#include <cstdlib>
#include <optional>
#include <string_view>
#include <vector>
#include <memory>
#include <mutex>
#include <string>
#include <thread>

namespace {

using namespace nv::notifications_detail;
using namespace nv::hybrid;

template <typename Fn>
void expect_invalid(Fn fn) {
  bool threw = false;
  try {
    fn();
  } catch (const nv::host::DirectError& e) {
    threw = (e.code() == NV_MOD_INVALID_ARG);
  }
  assert(threw);
}

const uint8_t* u8(std::string_view s) { return reinterpret_cast<const uint8_t*>(s.data()); }

bool url_ok(std::string_view s) { return nv_notif_validate_url(u8(s), s.size()) != 0; }
bool att_ok(std::string_view s) { return nv_notif_validate_attachment_uri(u8(s), s.size()) != 0; }

void test_v2_validators() {
  // Channel / action identifiers share the identifier policy with their own byte caps.
  assert(nv_notif_validate_channel_id(u8("alerts"), 6u));
  assert(!nv_notif_validate_channel_id(u8("has space"), 9u));
  const std::string long_channel(NV_MAX_NOTIFICATION_CHANNEL_ID_BYTES + 1u, 'c');
  assert(!nv_notif_validate_channel_id(u8(long_channel), long_channel.size()));
  assert(nv_notif_validate_action_id(u8("reply"), 5u));
  const std::string long_action(NV_MAX_NOTIFICATION_ACTION_ID_BYTES + 1u, 'a');
  assert(!nv_notif_validate_action_id(u8(long_action), long_action.size()));
  assert(!nv_notif_validate_action_id(nullptr, 0u));

  // URLs: relative paths and app schemes pass; script/data schemes are rejected even when hidden
  // behind case changes or leading/trailing ASCII or Unicode whitespace.
  assert(url_ok("/inbox/42"));
  assert(url_ok("myapp://builds/42?tab=logs"));
  assert(url_ok("https://example.com/a b"));  // embedded space is not an edge
  assert(!url_ok(""));
  assert(!url_ok("JavaScript:alert(1)"));
  assert(!url_ok("vbscript:msgbox"));
  assert(!url_ok("data:text/html,<script>"));
  assert(!url_ok(" javascript:alert(1)"));
  assert(!url_ok("\tjavascript:alert(1)"));                // control char
  assert(!url_ok("\xC2\xA0vbscript:foo"));                 // U+00A0 NBSP prefix
  assert(!url_ok("\xE3\x80\x80" "data:text/html,x"));     // U+3000 ideographic space prefix
  assert(!url_ok("/trailing "));
  assert(!url_ok("/trailing\xE2\x80\xA8"));                // U+2028 (Bidi/separator)
  assert(!url_ok("   "));
  assert(!url_ok("/zw\xE2\x80\x8Bpath"));                  // U+200B
  assert(!url_ok("/bad\xC0\xAF"));                         // overlong UTF-8
  const std::string long_url(NV_MAX_NOTIFICATION_URL_BYTES + 1u, 'u');
  assert(!url_ok(long_url));
  const std::string max_url = "/" + std::string(NV_MAX_NOTIFICATION_URL_BYTES - 1u, 'u');
  assert(url_ok(max_url));

  // Attachment URIs need an allowed scheme and a non-empty host or path.
  assert(att_ok("file:///tmp/a.png"));
  assert(att_ok("asset://images/a.png"));
  assert(att_ok("https://cdn.example.com/a.png"));
  assert(att_ok("https://cdn.example.com"));
  assert(!att_ok("https://"));
  assert(!att_ok("https:///a.png"));
  assert(!att_ok("https://?x=1"));
  assert(!att_ok("file://"));
  assert(!att_ok("file:///"));
  assert(!att_ok("asset://"));
  assert(!att_ok("http://insecure.example/a.png"));
  assert(!att_ok("HTTPS://cdn.example.com/a.png"));
  assert(!att_ok(" https://cdn.example.com/a.png"));
  assert(!att_ok("data:image/png;base64,AAAA"));
  assert(nv_notif_validate_mime_type(u8("image/png"), 9u));
  assert(!nv_notif_validate_mime_type(u8("   "), 3u));
  assert(!nv_notif_validate_mime_type(nullptr, 0u));
  const std::string long_mime(NV_MAX_NOTIFICATION_MIME_TYPE_BYTES + 1u, 'm');
  assert(!nv_notif_validate_mime_type(u8(long_mime), long_mime.size()));

  // Triggers mirror Rust `validate_notification_trigger`.
  assert(nv_notif_validate_trigger(NV_NOTIF_TRIGGER_IMMEDIATE, 0, 0u, 0u, 0u, 0));
  assert(nv_notif_validate_trigger(NV_NOTIF_TRIGGER_DELAY_SECONDS, 1, 0u, 0u, 0u, 0));
  assert(!nv_notif_validate_trigger(NV_NOTIF_TRIGGER_DELAY_SECONDS, 0, 0u, 0u, 0u, 0));
  assert(!nv_notif_validate_trigger(NV_NOTIF_TRIGGER_DELAY_SECONDS, -5, 0u, 0u, 0u, 0));
  assert(!nv_notif_validate_trigger(NV_NOTIF_TRIGGER_DELAY_SECONDS, 59, 0u, 0u, 0u, 1));
  assert(nv_notif_validate_trigger(NV_NOTIF_TRIGGER_DELAY_SECONDS, 60, 0u, 0u, 0u, 1));
  assert(nv_notif_validate_trigger(NV_NOTIF_TRIGGER_UNIX_TIMESTAMP_MS, 1, 0u, 0u, 0u, 0));
  assert(!nv_notif_validate_trigger(NV_NOTIF_TRIGGER_UNIX_TIMESTAMP_MS, 1, 0u, 0u, 0u, 1));
  assert(!nv_notif_validate_trigger(NV_NOTIF_TRIGGER_UNIX_TIMESTAMP_MS, 0, 0u, 0u, 0u, 0));
  assert(nv_notif_validate_trigger(NV_NOTIF_TRIGGER_CALENDAR_DAILY, 0, 23u, 59u, 0u, 1));
  assert(!nv_notif_validate_trigger(NV_NOTIF_TRIGGER_CALENDAR_DAILY, 0, 24u, 0u, 0u, 1));
  assert(!nv_notif_validate_trigger(NV_NOTIF_TRIGGER_CALENDAR_DAILY, 0, 0u, 60u, 0u, 1));
  assert(nv_notif_validate_trigger(NV_NOTIF_TRIGGER_CALENDAR_WEEKLY, 0, 9u, 30u, 1u, 1));
  assert(nv_notif_validate_trigger(NV_NOTIF_TRIGGER_CALENDAR_WEEKLY, 0, 9u, 30u, 7u, 1));
  assert(!nv_notif_validate_trigger(NV_NOTIF_TRIGGER_CALENDAR_WEEKLY, 0, 9u, 30u, 0u, 1));
  assert(!nv_notif_validate_trigger(NV_NOTIF_TRIGGER_CALENDAR_WEEKLY, 0, 9u, 30u, 8u, 1));
  assert(!nv_notif_validate_trigger(5u, 0, 0u, 0u, 0u, 0));

  // Replies and data entries.
  assert(nv_notif_validate_reply(nullptr, 0u));
  assert(nv_notif_validate_reply(u8("ok\nthanks"), 9u));
  assert(!nv_notif_validate_reply(u8("a\0b"), 3u));
  const std::string long_reply(NV_MAX_NOTIFICATION_REPLY_BYTES + 1u, 'r');
  assert(!nv_notif_validate_reply(u8(long_reply), long_reply.size()));
  assert(nv_notif_validate_data_entry(u8("k"), 1u, u8("v"), 1u));
  assert(nv_notif_validate_data_entry(u8("k"), 1u, nullptr, 0u));
  assert(!nv_notif_validate_data_entry(u8("bad key"), 7u, u8("v"), 1u));
  const std::string long_value(NV_MAX_NOTIFICATION_DATA_VALUE_BYTES + 1u, 'v');
  assert(!nv_notif_validate_data_entry(u8("k"), 1u, u8(long_value), long_value.size()));
}

NotificationRequest base_request() {
  NotificationRequest r{};
  r.id = "v2-1";
  r.title = "Hello";
  r.body = "Body";
  return r;
}

NotificationAction text_input(std::string id, std::optional<std::string> placeholder,
                              std::optional<std::string> submit) {
  NotificationAction a{};
  a.id = std::move(id);
  a.label = "Reply";
  a.kind = NotificationActionKind::TextInput;
  a.inputPlaceholder = std::move(placeholder);
  a.submitLabel = std::move(submit);
  return a;
}

void test_v2_request_and_channel_sanitization() {
  NotificationRequest full = base_request();
  full.channelId = "alerts";
  full.url = "myapp://inbox/1";
  full.trigger = NotificationTrigger{NotificationTriggerKind::CalendarWeekly, 0, 9u, 30u, 1u, true, false};
  full.actions = {text_input("reply", std::string("Type\x07 here"), std::string(" \xE2\x80\x8B "))};
  full.attachments = {NotificationAttachment{"https://cdn.example.com/a.png", NotificationAttachmentKind::Image, std::string("image/png")}};
  full.data = {NotificationDataEntry{"thread", std::string("t-1\x01\xE2\x80\xAE")}};
  const auto clean = sanitize_show_request(full);
  assert(clean.channel_id == std::optional<std::string>("alerts"));
  assert(clean.url == std::optional<std::string>("myapp://inbox/1"));
  assert(clean.trigger.has_value() && clean.trigger->weekday == 1u);
  assert(clean.action_specs.size() == 1u);
  assert(clean.action_specs[0].inputPlaceholder == std::optional<std::string>("Type here"));
  assert(!clean.action_specs[0].submitLabel.has_value());  // blank -> nullopt
  assert(clean.attachments.size() == 1u);
  assert(clean.data.size() == 1u && clean.data[0].value == "t-1");

  expect_invalid([] { auto r = base_request(); r.channelId = "bad channel"; (void)sanitize_show_request(r); });
  expect_invalid([] { auto r = base_request(); r.channelId = ""; (void)sanitize_show_request(r); });
  expect_invalid([] { auto r = base_request(); r.url = " javascript:alert(1)"; (void)sanitize_show_request(r); });
  expect_invalid([] { auto r = base_request(); r.url = "data:text/html,x"; (void)sanitize_show_request(r); });
  expect_invalid([] {
    auto r = base_request();
    r.trigger = NotificationTrigger{NotificationTriggerKind::CalendarDaily, 0, 24u, 0u, 0u, true, false};
    (void)sanitize_show_request(r);
  });
  expect_invalid([] {
    auto r = base_request();
    r.trigger = NotificationTrigger{NotificationTriggerKind::DelaySeconds, 30, 0u, 0u, 0u, true, false};
    (void)sanitize_show_request(r);
  });
  expect_invalid([] {
    auto r = base_request();
    r.actions = {text_input("dup", std::nullopt, std::nullopt), text_input("dup", std::nullopt, std::nullopt)};
    (void)sanitize_show_request(r);
  });
  expect_invalid([] {
    auto r = base_request();
    NotificationAction b{};
    b.id = "btn";
    b.label = "Open";
    b.kind = NotificationActionKind::Button;
    b.inputPlaceholder = "not allowed on buttons";
    r.actions = {b};
    (void)sanitize_show_request(r);
  });
  expect_invalid([] {
    auto r = base_request();
    r.actions = {text_input("bad id", std::nullopt, std::nullopt)};
    (void)sanitize_show_request(r);
  });
  expect_invalid([] {
    auto r = base_request();
    r.actions = {text_input("t", std::string(NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES + 1u, 'p'), std::nullopt)};
    (void)sanitize_show_request(r);
  });
  expect_invalid([] {
    auto r = base_request();
    r.actions = {text_input("t", std::nullopt, std::string("a\0b", 3u))};
    (void)sanitize_show_request(r);
  });
  expect_invalid([] {
    auto r = base_request();
    r.attachments = {NotificationAttachment{"https://", NotificationAttachmentKind::Image, std::nullopt}};
    (void)sanitize_show_request(r);
  });
  expect_invalid([] {
    auto r = base_request();
    r.attachments = {NotificationAttachment{"file:///a.png", NotificationAttachmentKind::Image, std::string("")}};
    (void)sanitize_show_request(r);
  });
  expect_invalid([] {
    auto r = base_request();
    for (size_t i = 0u; i <= NV_MAX_NOTIFICATION_ATTACHMENTS; ++i) {
      r.attachments.push_back(NotificationAttachment{"asset://a.png", NotificationAttachmentKind::Image, std::nullopt});
    }
    (void)sanitize_show_request(r);
  });
  expect_invalid([] {
    auto r = base_request();
    r.data = {NotificationDataEntry{"bad key", "v"}};
    (void)sanitize_show_request(r);
  });
  expect_invalid([] {
    auto r = base_request();
    for (size_t i = 0u; i <= NV_MAX_NOTIFICATION_DATA_ENTRIES; ++i) {
      r.data.push_back(NotificationDataEntry{"k" + std::to_string(i), "v"});
    }
    (void)sanitize_show_request(r);
  });

  NotificationChannelSpec channel{};
  channel.id = "alerts";
  channel.name = "Alerts\x07\xE2\x80\xAE";
  channel.description = std::string(" \xE2\x80\x8B ");
  channel.groupId = "work";
  const auto clean_channel = sanitize_channel_spec(channel);
  assert(clean_channel.name == "Alerts");
  assert(!clean_channel.description.has_value());
  assert(clean_channel.groupId == std::optional<std::string>("work"));
  expect_invalid([&] { auto c = channel; c.id = "bad id"; (void)sanitize_channel_spec(c); });
  expect_invalid([&] { auto c = channel; c.name = "   "; (void)sanitize_channel_spec(c); });
  expect_invalid([&] { auto c = channel; c.groupId = ""; (void)sanitize_channel_spec(c); });
  expect_invalid([&] {
    auto c = channel;
    c.description = std::string(NV_MAX_NOTIFICATION_CHANNEL_DESC_BYTES + 1u, 'd');
    (void)sanitize_channel_spec(c);
  });
}

void push_id(PendingEventRing& ring, NotificationEventKind kind, const std::string& id) {
  ring.push(static_cast<uint8_t>(kind), reinterpret_cast<const uint8_t*>(id.data()), id.size(),
            0xFFFFFFFFu, 0xFFFFFFFFu);
}

struct BlockingCtx {
  std::mutex mu;
  std::condition_variable cv;
  bool entered = false;
  bool release = false;
  std::atomic<int> emits{0};
};

int32_t blocking_emit(void* raw, NvSurfaceToken, NvHostServiceId, uint32_t, uint32_t,
                      const uint8_t*, size_t) {
  auto* c = static_cast<BlockingCtx*>(raw);
  {
    std::unique_lock<std::mutex> lk(c->mu);
    c->entered = true;
    c->cv.notify_all();
    c->cv.wait(lk, [&] { return c->release; });
  }
  c->emits.fetch_add(1, std::memory_order_acq_rel);
  return NV_MOD_OK;
}

/// A second concurrent clear (sink already null) must still wait for the in-flight emit.
void test_concurrent_double_clear_drains() {
  for (int iter = 0; iter < 8; ++iter) {
    PendingEventRing ring;
    auto ctx = std::make_unique<BlockingCtx>();
    ring.set_event_sink(NvDirectEventSink{ctx.get(), &blocking_emit});
    std::thread emitter([&] { push_id(ring, NotificationEventKind::Clicked, "double-clear"); });
    {
      std::unique_lock<std::mutex> lk(ctx->mu);
      ctx->cv.wait(lk, [&] { return ctx->entered; });
    }
    std::atomic<bool> first_done{false};
    std::atomic<bool> second_done{false};
    std::thread first([&] {
      ring.set_event_sink(NvDirectEventSink{nullptr, nullptr});
      first_done.store(true, std::memory_order_release);
    });
    std::this_thread::sleep_for(std::chrono::milliseconds(5));
    std::thread second([&] {
      ring.set_event_sink(NvDirectEventSink{nullptr, nullptr});
      second_done.store(true, std::memory_order_release);
    });
    std::this_thread::sleep_for(std::chrono::milliseconds(10));
    assert(!first_done.load(std::memory_order_acquire));
    assert(!second_done.load(std::memory_order_acquire));
    {
      std::lock_guard<std::mutex> lk(ctx->mu);
      ctx->release = true;
      ctx->cv.notify_all();
    }
    second.join();
    // Free the sink context as soon as the *second* clear returns — ASan catches any UAF.
    assert(ctx->emits.load(std::memory_order_acquire) == 1);
    ctx.reset();
    first.join();
    emitter.join();
  }
}

struct CrossCtx {
  PendingEventRing* ring_1 = nullptr;
  PendingEventRing* ring_2 = nullptr;
  std::atomic<int> hops{0};
};

int32_t ring_1_emit(void* raw, NvSurfaceToken, NvHostServiceId, uint32_t, uint32_t,
                    const uint8_t*, size_t) {
  auto* c = static_cast<CrossCtx*>(raw);
  c->hops.fetch_add(1, std::memory_order_acq_rel);
  push_id(*c->ring_2, NotificationEventKind::Clicked, "cross-2");
  return NV_MOD_OK;
}

int32_t ring_2_emit(void* raw, NvSurfaceToken, NvHostServiceId, uint32_t, uint32_t,
                    const uint8_t*, size_t) {
  auto* c = static_cast<CrossCtx*>(raw);
  c->hops.fetch_add(1, std::memory_order_acq_rel);
  c->ring_1->set_event_sink(NvDirectEventSink{nullptr, nullptr});
  return NV_MOD_OK;
}

/// `ring_1 -> ring_2 -> ring_1.set_event_sink(null)` on one thread must not self-deadlock.
void test_cross_instance_reentrant_clear() {
  PendingEventRing ring_1;
  PendingEventRing ring_2;
  CrossCtx ctx{&ring_1, &ring_2};
  ring_1.set_event_sink(NvDirectEventSink{&ctx, &ring_1_emit});
  ring_2.set_event_sink(NvDirectEventSink{&ctx, &ring_2_emit});
  std::mutex mu;
  std::condition_variable cv;
  bool done = false;
  std::thread worker([&] {
    push_id(ring_1, NotificationEventKind::Clicked, "cross-1");
    std::lock_guard<std::mutex> lk(mu);
    done = true;
    cv.notify_all();
  });
  {
    std::unique_lock<std::mutex> lk(mu);
    const bool finished = cv.wait_for(lk, std::chrono::seconds(5), [&] { return done; });
    if (!finished) {
      std::fputs("cross-instance re-entrant clear deadlocked\n", stderr);
      std::abort();
    }
  }
  worker.join();
  assert(ctx.hops.load() == 2);
  push_id(ring_1, NotificationEventKind::Dismissed, "after-clear");
  assert(ctx.hops.load() == 2);
  ring_2.set_event_sink(NvDirectEventSink{nullptr, nullptr});
  assert(ring_1.drain().size() == 2u);
  assert(ring_2.drain().size() == 1u);
}

}  // namespace

int main() {
  using namespace nv::notifications_detail;
  using namespace nv::hybrid;

  // 1. validate_id, sanitize_show_request, and full contract.rs validation/sanitization parity.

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
  assert(sanitized.action_specs.size() == 1u && sanitized.action_specs[0].label == "GoNow");
  assert(sanitized.actions.count == 1u && sanitized.actions.lens[0] == 5u);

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

  std::vector<NotificationAction> ok_actions(NV_MAX_NOTIFICATION_ACTIONS, make_action("a", "Act"));
  auto pack = ActionSlicePack::pack(ok_actions);
  assert(pack.count == NV_MAX_NOTIFICATION_ACTIONS);
  assert(pack.lens[0] == 3u && pack.ptrs[0] == reinterpret_cast<const uint8_t*>(ok_actions[0].label.data()));

  test_v2_validators();
  test_v2_request_and_channel_sanitization();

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

  test_concurrent_double_clear_drains();
  test_cross_instance_reentrant_clear();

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
