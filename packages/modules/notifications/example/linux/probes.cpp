// Headless `--self-test` probes of the Linux notifications showcase (policy validation, wire
// codec, and v2 behaviour without a session bus).
#include "showcase.hpp"

namespace nv_showcase {

const char* permission_name(NotificationPermission perm) noexcept {
  switch (perm) {
    case NotificationPermission::NotDetermined: return "NotDetermined";
    case NotificationPermission::Denied: return "Denied";
    case NotificationPermission::Granted: return "Granted";
    case NotificationPermission::Provisional: return "Provisional";
  }
  return "Unknown";
}

static NotificationAction make_action(std::string id, std::string label,
                                      NotificationActionKind kind = NotificationActionKind::Button,
                                      bool foreground = true) {
  NotificationAction action{};
  action.id = std::move(id);
  action.label = std::move(label);
  action.kind = kind;
  action.foreground = foreground;
  return action;
}

// "Reply" is an inline text field where the session's portal advertises `im.reply-with-text`
// (`capabilities().supportsInlineReply`), otherwise a plain button.
std::vector<NotificationAction> default_actions() {
  return {make_action("open", "Open"),
          make_action("reply", "Reply", NotificationActionKind::TextInput, false),
          make_action("dismiss", "Dismiss")};
}

std::string describe_event(const NotificationEventRecord& ev) {
  const char* kind = (ev.kind == NotificationEventKind::Clicked)   ? "Clicked"
                     : (ev.kind == NotificationEventKind::Replied) ? "Replied"
                                                                   : "Dismissed";
  std::string line = std::string(kind) + " id=" + ev.id;
  line += ev.actionId.has_value() ? " action=" + *ev.actionId : std::string(" body");
  if (ev.kind != NotificationEventKind::Dismissed) {
    line += ev.foreground ? " foreground" : " background";
  }
  if (ev.replyText.has_value()) line += " reply=\"" + *ev.replyText + "\"";
  if (ev.url.has_value()) line += " url=" + *ev.url;
  for (const auto& e : ev.data) line += " " + e.key + "=" + e.value;
  return line;
}

NotificationRequest make_valid_request() {
  NotificationRequest req{};
  req.id = "linux-demo-1";
  req.title = "Build Complete";
  req.body = "GTK4 + GIO org.freedesktop.Notifications showcase";
  req.subtitle = "NativeView";
  req.tag = "build-status";
  req.urgency = NotificationUrgency::Normal;
  req.silent = false;
  req.actions = default_actions();
  return req;
}

bool verify_policy_validation_probes(LinuxNotificationsHost& host, std::string* detail) {
  auto check_show = [&](const char* label, auto mutator) {
    return expect_direct_error(
        NV_MOD_INVALID_ARG,
        [&] {
          auto req = make_valid_request();
          mutator(req);
          host.scheduleOrShow(kSurface, req);
        },
        label, detail);
  };

  if (!check_show("empty id", [](auto& r) { r.id.clear(); })) return false;
  if (!expect_direct_error(NV_MOD_INVALID_ARG, [&] { host.cancelNotification(kSurface, ""); },
                           "empty id (cancel)", detail)) {
    return false;
  }
  if (!check_show("empty title", [](auto& r) { r.title.clear(); })) return false;
  if (!check_show("blank title", [](auto& r) { r.title = "   \t  "; })) return false;
  if (!check_show("embedded NUL in id", [](auto& r) { r.id.assign("bad\0id", 6u); })) return false;
  if (!check_show("embedded NUL in body", [](auto& r) { r.body.assign("a\0b", 3u); })) return false;
  if (!check_show("oversized id",
                  [](auto& r) { r.id.assign(NV_MAX_NOTIFICATION_ID_BYTES + 1u, 'a'); })) {
    return false;
  }
  if (!check_show("oversized title",
                  [](auto& r) { r.title.assign(NV_MAX_NOTIFICATION_TITLE_BYTES + 1u, 't'); })) {
    return false;
  }
  if (!check_show("oversized body",
                  [](auto& r) { r.body.assign(NV_MAX_NOTIFICATION_BODY_BYTES + 1u, 'b'); })) {
    return false;
  }
  if (!check_show("oversized subtitle", [](auto& r) {
        r.subtitle = std::string(NV_MAX_NOTIFICATION_SUBTITLE_BYTES + 1u, 's');
      })) {
    return false;
  }
  if (!check_show("oversized tag", [](auto& r) {
        r.tag = std::string(NV_MAX_NOTIFICATION_TAG_BYTES + 1u, 'g');
      })) {
    return false;
  }
  if (!check_show("too many actions", [](auto& r) {
        r.actions.clear();
        for (size_t i = 0; i <= NV_MAX_NOTIFICATION_ACTIONS; ++i) {
          r.actions.push_back(make_action("act-" + std::to_string(i), "Act"));
        }
      })) {
    return false;
  }
  if (!check_show("oversized action label", [](auto& r) {
        r.actions = {make_action("long", std::string(NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES + 1u, 'x'))};
      })) {
    return false;
  }
  if (!check_show("invalid action id", [](auto& r) {
        r.actions = {make_action("has space", "Open")};
      })) {
    return false;
  }

  if (detail != nullptr) {
    *detail = "14 NvNotificationsPolicy probes rejected with NV_MOD_INVALID_ARG";
  }
  return true;
}

void destroy_idle_payload(gpointer data) noexcept {
  delete static_cast<IdleLogPayload*>(data);
}

gboolean on_idle_append_log(gpointer data) noexcept {
  auto* payload = static_cast<IdleLogPayload*>(data);
  if (payload != nullptr) {
    try {
      if (payload->ui_log != nullptr) {
        payload->ui_log->append_on_main(payload->line);
      }
    } catch (...) {
    }
  }
  return G_SOURCE_REMOVE;
}

int32_t EventCollector::on_direct_event(void* ctx, NvSurfaceToken, NvHostServiceId service_id,
                                        uint32_t event_id, uint32_t, const uint8_t* ptr,
                                        size_t len) noexcept {
  try {
    if (ctx == nullptr || service_id != NV_MOD_NOTIFICATIONS_SERVICE_ID) return NV_MOD_OK;
    if (len != 0u && ptr == nullptr) return NV_MOD_CODEC;
    auto* self = static_cast<EventCollector*>(ctx);
    nv::host::WireReader reader(len != 0u ? std::span<const uint8_t>(ptr, len)
                                          : std::span<const uint8_t>{});
    std::string summary;
    if (event_id == NV_MOD_NOTIFICATIONS_EVENT_CLICKED) {
      const auto ev = nv::hybrid::NotificationsClickedEvent::decode_wire(reader);
      if (!reader.require_end()) return NV_MOD_CODEC;
      summary = "push " + describe_event(ev.event);
    } else if (event_id == NV_MOD_NOTIFICATIONS_EVENT_PUSH_RECEIVED) {
      const auto ev = nv::hybrid::NotificationsPushReceivedEvent::decode_wire(reader);
      if (!reader.require_end()) return NV_MOD_CODEC;
      summary = "push message(id=" + ev.message.id + ", body=" + ev.message.body.value_or("") + ")";
    } else if (event_id == NV_MOD_NOTIFICATIONS_EVENT_PUSH_TOKEN_CHANGED) {
      const auto ev = nv::hybrid::NotificationsPushTokenChangedEvent::decode_wire(reader);
      if (!reader.require_end()) return NV_MOD_CODEC;
      summary = "push endpoint(" + ev.registration.token + ")";
    } else if (event_id == NV_MOD_NOTIFICATIONS_EVENT_DISMISSED) {
      const auto ev = nv::hybrid::NotificationsDismissedEvent::decode_wire(reader);
      if (!reader.require_end()) return NV_MOD_CODEC;
      summary = "push dismissed(id=" + ev.id + ")";
    } else {
      summary = "push unknown(event_id=" + std::to_string(event_id) + ")";
    }
    std::shared_ptr<UiLogSink> target_ui;
    {
      std::lock_guard<std::mutex> lock(self->mu);
      self->lines.push_back(summary);
      target_ui = self->ui_log;
    }
    if (target_ui != nullptr && target_ui->alive.load(std::memory_order_acquire)) {
      auto* payload = new IdleLogPayload{std::move(target_ui), std::move(summary)};
      g_idle_add_full(G_PRIORITY_DEFAULT_IDLE, on_idle_append_log, payload, destroy_idle_payload);
    }
    return NV_MOD_OK;
  } catch (...) {
    return NV_MOD_INTERNAL_ERROR;
  }
}

namespace {

bool verify_event_codec_probes(EventCollector& collector, std::string* detail) {
  const auto emit = [&](uint32_t event_id, const uint8_t* ptr, size_t len) {
    return EventCollector::on_direct_event(&collector, kSurface, NV_MOD_NOTIFICATIONS_SERVICE_ID,
                                           event_id, 0u, ptr, len);
  };

  if (emit(NV_MOD_NOTIFICATIONS_EVENT_CLICKED, nullptr, 4u) != NV_MOD_CODEC) {
    if (detail != nullptr) *detail = "null ptr with non-zero len did not return NV_MOD_CODEC";
    return false;
  }

  const uint8_t truncated_payload[] = {0x04u, 0x00u, 0x00u, 0x00u, 'a'};
  if (emit(NV_MOD_NOTIFICATIONS_EVENT_CLICKED, truncated_payload, sizeof(truncated_payload)) !=
          NV_MOD_CODEC ||
      emit(NV_MOD_NOTIFICATIONS_EVENT_DISMISSED, truncated_payload, sizeof(truncated_payload)) !=
          NV_MOD_CODEC) {
    if (detail != nullptr) *detail = "truncated event payload did not return NV_MOD_CODEC";
    return false;
  }

  nv::host::WireWriter clicked_w;
  nv::hybrid::NotificationsClickedEvent clicked_ev{};
  clicked_ev.event.kind = NotificationEventKind::Clicked;
  clicked_ev.event.id = "demo-1";
  clicked_ev.event.actionId = "dismiss";
  clicked_ev.event.actionIndex = 1u;
  clicked_ev.encode_wire(clicked_w);
  auto clicked_trailing = clicked_w.take_bytes();
  const size_t clicked_exact_len = clicked_trailing.size();
  clicked_trailing.push_back(0xFFu);
  if (emit(NV_MOD_NOTIFICATIONS_EVENT_CLICKED, clicked_trailing.data(), clicked_trailing.size()) !=
      NV_MOD_CODEC) {
    if (detail != nullptr) *detail = "clicked payload with trailing byte did not return NV_MOD_CODEC";
    return false;
  }

  nv::host::WireWriter dismissed_w;
  nv::hybrid::NotificationsDismissedEvent dismissed_ev{"demo-1"};
  dismissed_ev.encode_wire(dismissed_w);
  auto dismissed_trailing = dismissed_w.take_bytes();
  dismissed_trailing.push_back(0xAAu);
  if (emit(NV_MOD_NOTIFICATIONS_EVENT_DISMISSED, dismissed_trailing.data(),
           dismissed_trailing.size()) != NV_MOD_CODEC) {
    if (detail != nullptr) {
      *detail = "dismissed payload with trailing byte did not return NV_MOD_CODEC";
    }
    return false;
  }

  if (emit(NV_MOD_NOTIFICATIONS_EVENT_CLICKED, clicked_trailing.data(), clicked_exact_len) !=
      NV_MOD_OK) {
    if (detail != nullptr) *detail = "valid clicked payload did not return NV_MOD_OK";
    return false;
  }
  {
    std::lock_guard<std::mutex> lock(collector.mu);
    if (collector.lines.size() != 1u) {
      if (detail != nullptr) *detail = "malformed payloads polluted collector.lines";
      return false;
    }
  }
  return true;
}

/// Without a session bus every v2 capability is reported absent and every OS call degrades to
/// `NV_MOD_UNSUPPORTED` (lists stay empty, push callbacks fire synchronously).
bool verify_headless_v2(LinuxNotificationsHost& host, std::string* detail) {
  const auto caps = host.capabilities(kSurface);
  if (caps.supportsScheduling || caps.supportsActionButtons || caps.supportsRemotePush ||
      caps.supportsAppBadge || caps.supportsInlineReply || caps.supportsSandboxedPortal ||
      caps.pushTransport != nv::hybrid::PushTransportKind::None) {
    *detail = "headless capabilities advertise features";
    return false;
  }
  if (!host.listPending(kSurface).empty() || !host.listDelivered(kSurface).empty() ||
      !host.pollPushMessages(kSurface).empty() || host.currentPushRegistration(kSurface)) {
    *detail = "headless lists are not empty";
    return false;
  }
  auto scheduled = make_valid_request();
  scheduled.trigger = nv::hybrid::NotificationTrigger{
      nv::hybrid::NotificationTriggerKind::DelaySeconds, 30, 0u, 0u, 0u, false, false};
  if (!expect_direct_error(NV_MOD_UNSUPPORTED, [&] { host.scheduleOrShow(kSurface, scheduled); },
                           "headless scheduled scheduleOrShow", detail) ||
      !expect_direct_error(NV_MOD_UNSUPPORTED, [&] { host.setBadgeCount(kSurface, 3u); },
                           "headless setBadgeCount", detail)) {
    return false;
  }
  int32_t push_status = NV_MOD_OK;
  host.registerPush(kSurface, 201u, nv::hybrid::PushRegisterConfig{},
                    [&](int32_t st, nv::hybrid::PushRegistration) { push_status = st; });
  int32_t unregister_status = NV_MOD_OK;
  host.unregisterPush(kSurface, 202u, [&](int32_t st) { unregister_status = st; });
  if (push_status != NV_MOD_UNSUPPORTED || unregister_status != NV_MOD_UNSUPPORTED) {
    *detail = "headless push registration did not report NV_MOD_UNSUPPORTED";
    return false;
  }
  return true;
}

}  // namespace

int run_self_test() {
  // Isolate D-Bus in-process so direct `--self-test` runs never connect to a live session bus
  // or autolaunch `dbus-launch` on X11 desktops outside CTest.
  g_setenv("DBUS_SESSION_BUS_ADDRESS", "disabled:", TRUE);
  g_unsetenv("XDG_RUNTIME_DIR");
  g_unsetenv("DISPLAY");

  LinuxNotificationsHost host;
  EventCollector collector{};
  host.set_event_sink(NvDirectEventSink{&collector, &EventCollector::on_direct_event});

  nv::hybrid::NotificationsHostRegistration reg(host);
  const auto* ops = reg.ops();
  if (ops == nullptr || ops->interface_id != NV_MOD_NOTIFICATIONS_SERVICE_ID ||
      ops->schema_hash != NV_MOD_NOTIFICATIONS_SCHEMA_HASH) {
    std::cerr << "FAIL: Direct-FFI NotificationsHostRegistration ops mismatch\n";
    return 1;
  }

  std::string detail;
  if (!verify_policy_validation_probes(host, &detail)) {
    std::cerr << "FAIL: policy validation probe failed: " << detail << "\n";
    return 1;
  }

  if (!expect_direct_error(
          NV_MOD_UNSUPPORTED, [&] { (void)host.checkPermission(kSurface); },
          "headless checkPermission", &detail) ||
      !expect_direct_error(
          NV_MOD_UNSUPPORTED, [&] { host.scheduleOrShow(kSurface, make_valid_request()); },
          "headless scheduleOrShow", &detail) ||
      !expect_direct_error(
          NV_MOD_UNSUPPORTED, [&] { host.cancelNotification(kSurface, "linux-demo-1"); },
          "headless cancelNotification", &detail) ||
      !expect_direct_error(
          NV_MOD_UNSUPPORTED, [&] { host.cancelAll(kSurface); }, "headless cancelAll", &detail)) {
    std::cerr << "FAIL: " << detail << "\n";
    return 1;
  }

  if (!host.pollEvents(kSurface).empty()) {
    std::cerr << "FAIL: expected empty pollEvents drain in headless mode\n";
    return 1;
  }

  bool uncancelled_done = false;
  int32_t uncancelled_status = NV_MOD_OK;
  auto uncancelled_perm = NotificationPermission::Granted;
  host.requestPermission(kSurface, 101u, [&](int32_t st, NotificationPermission perm) {
    uncancelled_done = true;
    uncancelled_status = st;
    uncancelled_perm = perm;
  });
  if (!uncancelled_done || uncancelled_status != NV_MOD_UNSUPPORTED ||
      uncancelled_perm != NotificationPermission::NotDetermined) {
    std::cerr << "FAIL: uncancelled requestPermission returned done=" << uncancelled_done
              << " status=" << uncancelled_status << "\n";
    return 1;
  }

  // Pre-cancel tombstone suppresses on_done cleanly.
  bool cancelled_done = false;
  host.cancel(kSurface, 102u);
  host.requestPermission(kSurface, 102u, [&](int32_t, NotificationPermission) {
    cancelled_done = true;
  });
  if (cancelled_done) {
    std::cerr << "FAIL: pre-cancelled requestPermission tombstone did not suppress callback\n";
    return 1;
  }

  std::string codec_detail;
  if (!verify_event_codec_probes(collector, &codec_detail)) {
    std::cerr << "FAIL: wire event codec probe failed: " << codec_detail << "\n";
    return 1;
  }

  std::string v2_detail;
  if (!verify_headless_v2(host, &v2_detail)) {
    std::cerr << "FAIL: headless v2 probe failed: " << v2_detail << "\n";
    return 1;
  }

  host.set_event_sink(NvDirectEventSink{nullptr, nullptr});
  std::cout << "PASS: notifications_linux_self_test (" << detail
            << "; headless D-Bus NV_MOD_UNSUPPORTED; v2 capabilities/schedule/badge/push "
               "degrade cleanly; tombstone cancel & wire codec verified)\n";
  return 0;
}

}  // namespace nv_showcase
