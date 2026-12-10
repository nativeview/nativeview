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
  // Dismissals carry no action/reply/url/data.
  auto dismissed = record(NotificationEventKind::Dismissed);
  dismissed.replyText = "x";
  ring.push_record(dismissed);
  // An oversized reply is rejected (not truncated).
  auto huge = record(NotificationEventKind::Replied);
  huge.replyText = std::string(NV_MAX_NOTIFICATION_REPLY_BYTES + 1u, 'r');
  ring.push_record(huge);
  // An invalid id never enters the queue.
  auto bad = record(NotificationEventKind::Clicked);
  bad.id = "two words";
  ring.push_record(bad);

  const auto events = ring.drain();
  check(events.size() == 4u, "four records queued");
  if (events.size() == 4u) {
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
