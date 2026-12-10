// Portable tests for `PendingEventRing::push_record` record normalization (mirrors `queues.rs`).
#include <nv/notifications/host_helpers.hpp>

#include <cstdio>
#include <string>

namespace {

int g_failures = 0;

void check(bool ok, const char* what) {
  if (!ok) {
    std::fprintf(stderr, "CHECK failed: %s\n", what);
    ++g_failures;
  }
}

nv::hybrid::NotificationEventRecord record(nv::hybrid::NotificationEventKind kind) {
  nv::hybrid::NotificationEventRecord rec{};
  rec.kind = kind;
  rec.id = "msg-1";
  rec.actionId = "reply";
  rec.actionIndex = 0u;
  rec.url = "app://inbox";
  rec.data = {{"k", "v"}};
  return rec;
}

}  // namespace

int main() {
  using nv::hybrid::NotificationEventKind;
  nv::notifications_detail::PendingEventRing ring;

  // Replies are control/Bidi-stripped (CR, C1, RLO) but keep LF/tab.
  auto replied = record(NotificationEventKind::Replied);
  replied.replyText = std::string("hi\r\nthere\t\xC2\x85\xE2\x80\xAE!");
  ring.push_record(replied);
  // A reply on a click is dropped.
  auto clicked = record(NotificationEventKind::Clicked);
  clicked.replyText = "smuggled";
  clicked.actionIndex = 99u;  // out of range -> dropped
  ring.push_record(clicked);
  // Dismissals carry no action/reply/url/data and are never foreground.
  auto dismissed = record(NotificationEventKind::Dismissed);
  dismissed.replyText = "x";
  dismissed.foreground = true;
  ring.push_record(dismissed);
  // An oversized reply is rejected (not truncated).
  auto huge = record(NotificationEventKind::Replied);
  huge.replyText = std::string(NV_MAX_NOTIFICATION_REPLY_BYTES + 1u, 'r');
  ring.push_record(huge);
  // An invalid id never enters the queue.
  auto bad = record(NotificationEventKind::Clicked);
  bad.id = "two words";
  ring.push_record(bad);
  // Body clicks are always foreground; background action clicks keep `foreground = false`.
  auto body = record(NotificationEventKind::Clicked);
  body.actionId.reset();
  body.actionIndex.reset();
  ring.push_record(body);
  auto background = record(NotificationEventKind::Clicked);
  ring.push_record(background);
  // Primitive core events (no per-action flag) default to foreground.
  const std::string prim_id = "msg-2";
  ring.push(static_cast<uint8_t>(NotificationEventKind::Clicked),
            reinterpret_cast<const uint8_t*>(prim_id.data()), prim_id.size(), 1u, 0xFFFFFFFFu);
  ring.push(static_cast<uint8_t>(NotificationEventKind::Dismissed),
            reinterpret_cast<const uint8_t*>(prim_id.data()), prim_id.size(), 0xFFFFFFFFu,
            0xFFFFFFFFu);

  const auto events = ring.drain();
  check(events.size() == 8u, "eight records queued");
  if (events.size() == 8u) {
    check(!events[0].foreground, "background reply stays background");
    check(!events[2].foreground, "dismissal never foreground");
    check(events[4].foreground, "body click forced foreground");
    check(!events[5].foreground, "background action click stays background");
    check(events[6].foreground && events[6].actionIndex == 1u, "primitive action defaults foreground");
    check(!events[7].foreground, "primitive dismissal not foreground");
    check(events[0].replyText == std::string("hi\nthere\t!"), "reply sanitized");
    check(events[0].actionId == std::string("reply") && events[0].actionIndex == 0u,
          "reply keeps action");
    check(!events[1].replyText.has_value(), "click reply dropped");
    check(!events[1].actionIndex.has_value(), "out-of-range index dropped");
    check(events[1].url == std::string("app://inbox"), "click keeps url");
    check(!events[2].replyText && !events[2].actionId && !events[2].actionIndex &&
              !events[2].url && events[2].data.empty(),
          "dismissal stripped");
    check(!events[3].replyText.has_value(), "oversized reply rejected");
  }
  if (g_failures != 0) {
    std::fprintf(stderr, "notifications event ring tests: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("notifications event ring tests: OK\n");
  return 0;
}
