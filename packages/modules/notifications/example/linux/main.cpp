// Standalone GTK4 + GIO (`org.freedesktop.Notifications`) showcase for
// `nativeview-notifications` (`nv::notifications::linux_host::LinuxNotificationsHost`).
#include <atomic>
#include <cstdint>
#include <cstring>
#include <exception>
#include <iostream>
#include <memory>
#include <mutex>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include <gtk/gtk.h>

#include <nv/notifications/linux/host.h>
#include <nv/notifications/nv_notifications_policy.generated.h>

namespace {

using nv::hybrid::NotificationAction;
using nv::hybrid::NotificationActionKind;
using nv::hybrid::NotificationEventKind;
using nv::hybrid::NotificationPermission;
using nv::hybrid::NotificationRequest;
using nv::hybrid::NotificationUrgency;
using nv::notifications::linux_host::LinuxNotificationsHost;

constexpr NvSurfaceToken kSurface{1u, 1u};

const char* permission_name(NotificationPermission perm) noexcept {
  switch (perm) {
    case NotificationPermission::NotDetermined: return "NotDetermined";
    case NotificationPermission::Denied: return "Denied";
    case NotificationPermission::Granted: return "Granted";
    case NotificationPermission::Provisional: return "Provisional";
  }
  return "Unknown";
}

NotificationAction make_action(std::string id, std::string label) {
  NotificationAction action{};
  action.id = std::move(id);
  action.label = std::move(label);
  action.kind = NotificationActionKind::Button;
  action.foreground = true;
  return action;
}

std::vector<NotificationAction> default_actions() {
  return {make_action("open", "Open"), make_action("dismiss", "Dismiss")};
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

template <class Fn>
bool expect_direct_error(int32_t expected_code, Fn&& fn, const char* label, std::string* detail) {
  try {
    fn();
  } catch (const nv::host::DirectError& err) {
    if (err.code() == expected_code) return true;
    if (detail != nullptr) {
      *detail = std::string(label) + " threw code=" + std::to_string(err.code()) +
                ", expected=" + std::to_string(expected_code);
    }
    return false;
  } catch (const std::exception& err) {
    if (detail != nullptr) *detail = std::string(label) + " threw: " + err.what();
    return false;
  }
  if (detail != nullptr) *detail = std::string(label) + " succeeded unexpectedly";
  return false;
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

struct UiLogSink {
  std::atomic<bool> alive{false};
  GtkTextBuffer* buffer = nullptr;

  void append_on_main(const std::string& line) noexcept {
    try {
      if (!alive.load(std::memory_order_acquire) || buffer == nullptr) return;
      GtkTextIter end{};
      gtk_text_buffer_get_end_iter(buffer, &end);
      const std::string text = line + "\n";
      gtk_text_buffer_insert(buffer, &end, text.c_str(), static_cast<int>(text.size()));
    } catch (...) {
    }
  }
};

struct IdleLogPayload {
  std::shared_ptr<UiLogSink> ui_log;
  std::string line;
};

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

struct EventCollector {
  std::mutex mu;
  std::vector<std::string> lines;
  std::shared_ptr<UiLogSink> ui_log;

  static int32_t on_direct_event(void* ctx, NvSurfaceToken, NvHostServiceId service_id,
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
        const auto& rec = ev.event;
        summary = std::string(rec.kind == NotificationEventKind::Replied ? "push replied(id="
                                                                          : "push clicked(id=") +
                  rec.id +
                  (rec.actionIndex.has_value()
                       ? (", action=" + std::to_string(*rec.actionIndex))
                       : std::string(", body")) +
                  ")";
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
};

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

  host.set_event_sink(NvDirectEventSink{nullptr, nullptr});
  std::cout << "PASS: notifications_linux_self_test (" << detail
            << "; headless D-Bus NV_MOD_UNSUPPORTED; tombstone cancel & wire codec verified)\n";
  return 0;
}

struct GuiState {
  EventCollector collector{};
  std::shared_ptr<UiLogSink> ui_log = std::make_shared<UiLogSink>();
  std::unique_ptr<LinuxNotificationsHost> host;
  GtkWindow* root_window = nullptr;
  GtkEditable* id_entry = nullptr;
  GtkEditable* title_entry = nullptr;
  GtkEditable* body_entry = nullptr;
  GtkDropDown* urgency_dropdown = nullptr;
  GtkCheckButton* silent_check = nullptr;

  void append_log(const std::string& line) noexcept { ui_log->append_on_main(line); }

  std::string current_id() const {
    if (id_entry == nullptr) return {};
    const char* s = gtk_editable_get_text(id_entry);
    return s != nullptr ? std::string(s) : std::string{};
  }

  NotificationRequest build_request_from_ui() const {
    NotificationRequest req{};
    req.id = current_id();
    if (title_entry != nullptr) {
      if (const char* s = gtk_editable_get_text(title_entry); s != nullptr) req.title = s;
    }
    if (body_entry != nullptr) {
      if (const char* s = gtk_editable_get_text(body_entry); s != nullptr) req.body = s;
    }
    const guint sel =
        urgency_dropdown != nullptr ? gtk_drop_down_get_selected(urgency_dropdown) : 1u;
    req.urgency = (sel == 0u)   ? NotificationUrgency::Low
                  : (sel == 2u) ? NotificationUrgency::Critical
                                : NotificationUrgency::Normal;
    req.silent = (silent_check != nullptr) && (gtk_check_button_get_active(silent_check) != FALSE);
    req.actions = default_actions();
    return req;
  }

  void clear_widgets() noexcept {
    ui_log->alive.store(false, std::memory_order_release);
    ui_log->buffer = nullptr;
    root_window = nullptr;
    id_entry = nullptr;
    title_entry = nullptr;
    body_entry = nullptr;
    urgency_dropdown = nullptr;
    silent_check = nullptr;
  }
};

template <class Fn>
void run_gui_action(GuiState* st, const char* op_name, Fn&& fn) noexcept {
  if (st == nullptr || st->host == nullptr) return;
  try {
    fn(*st);
  } catch (const nv::host::DirectError& err) {
    st->append_log(std::string(op_name) + " -> status=" + std::to_string(err.code()) + " (" +
                   err.what() + ")");
  } catch (const std::exception& err) {
    st->append_log(std::string(op_name) + " -> " + err.what());
  } catch (...) {
    st->append_log(std::string(op_name) + " -> unknown error");
  }
}

void on_check_perm(GtkButton*, gpointer data) noexcept {
  run_gui_action(static_cast<GuiState*>(data), "checkPermission", [](GuiState& st) {
    st.append_log(std::string("checkPermission -> ") +
                  permission_name(st.host->checkPermission(kSurface)));
  });
}

void on_show(GtkButton*, gpointer data) noexcept {
  run_gui_action(static_cast<GuiState*>(data), "scheduleOrShow", [](GuiState& st) {
    const auto req = st.build_request_from_ui();
    st.host->scheduleOrShow(kSurface, req);
    st.append_log("scheduleOrShow(id=" + req.id + ") -> OK");
  });
}

void on_cancel_one(GtkButton*, gpointer data) noexcept {
  run_gui_action(static_cast<GuiState*>(data), "cancelNotification", [](GuiState& st) {
    const std::string id = st.current_id();
    st.host->cancelNotification(kSurface, id);
    st.append_log("cancelNotification(id=" + id + ") -> OK");
  });
}

void on_cancel_all(GtkButton*, gpointer data) noexcept {
  run_gui_action(static_cast<GuiState*>(data), "cancelAll", [](GuiState& st) {
    st.host->cancelAll(kSurface);
    st.append_log("cancelAll -> OK");
  });
}

void on_poll_events(GtkButton*, gpointer data) noexcept {
  run_gui_action(static_cast<GuiState*>(data), "pollEvents", [](GuiState& st) {
    const auto events = st.host->pollEvents(kSurface);
    st.append_log("pollEvents -> count=" + std::to_string(events.size()));
    for (const auto& ev : events) {
      const char* kind = (ev.kind == NotificationEventKind::Clicked)   ? "Clicked"
                         : (ev.kind == NotificationEventKind::Replied) ? "Replied"
                                                                       : "Dismissed";
      std::string line = std::string("  ") + kind + " id=" + ev.id;
      if (ev.actionIndex.has_value()) line += " action=" + std::to_string(*ev.actionIndex);
      st.append_log(line);
    }
  });
}

void on_probe_invalid(GtkButton*, gpointer data) noexcept {
  run_gui_action(static_cast<GuiState*>(data), "probe", [](GuiState& st) {
    std::string detail;
    const bool ok = verify_policy_validation_probes(*st.host, &detail);
    st.append_log(std::string("probe -> ") + (ok ? "PASS: " : "FAIL: ") + detail);
  });
}

void on_window_destroy(GtkWidget*, gpointer data) noexcept {
  if (auto* st = static_cast<GuiState*>(data); st != nullptr) st->clear_widgets();
}

void on_app_shutdown(GApplication*, gpointer data) noexcept {
  auto* st = static_cast<GuiState*>(data);
  if (st == nullptr) return;
  st->clear_widgets();
  if (st->host != nullptr) {
    st->host->set_event_sink(NvDirectEventSink{nullptr, nullptr});
    st->host.reset();
  }
}

void on_activate(GtkApplication* app, gpointer data) noexcept {
  auto* st = static_cast<GuiState*>(data);
  if (st == nullptr) return;
  if (st->root_window != nullptr) {
    gtk_window_present(st->root_window);
    return;
  }
  GtkWidget* window = nullptr;
  try {
    window = gtk_application_window_new(app);
    g_signal_connect(window, "destroy", G_CALLBACK(on_window_destroy), st);
    gtk_window_set_title(GTK_WINDOW(window), "NV Notifications Linux Showcase");
    gtk_window_set_default_size(GTK_WINDOW(window), 760, 520);
    st->root_window = GTK_WINDOW(window);

    if (st->host == nullptr) st->host = std::make_unique<LinuxNotificationsHost>();
    {
      std::lock_guard<std::mutex> lock(st->collector.mu);
      st->collector.ui_log = st->ui_log;
    }
    st->host->set_event_sink(NvDirectEventSink{&st->collector, &EventCollector::on_direct_event});

    GtkWidget* root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_widget_set_margin_top(root, 12);
    gtk_widget_set_margin_bottom(root, 12);
    gtk_widget_set_margin_start(root, 12);
    gtk_widget_set_margin_end(root, 12);
    gtk_box_append(
        GTK_BOX(root),
        gtk_label_new(
            "LinuxNotificationsHost: GTK4 UI + pure-C11 GIO org.freedesktop.Notifications D-Bus"));

    GtkWidget* grid = gtk_grid_new();
    gtk_grid_set_row_spacing(GTK_GRID(grid), 6);
    gtk_grid_set_column_spacing(GTK_GRID(grid), 8);

    GtkWidget* id_entry = gtk_entry_new();
    gtk_editable_set_text(GTK_EDITABLE(id_entry), "demo-alert");
    gtk_widget_set_hexpand(id_entry, TRUE);
    st->id_entry = GTK_EDITABLE(id_entry);

    GtkWidget* title_entry = gtk_entry_new();
    gtk_editable_set_text(GTK_EDITABLE(title_entry), "Build Complete");
    gtk_widget_set_hexpand(title_entry, TRUE);
    st->title_entry = GTK_EDITABLE(title_entry);

    GtkWidget* body_entry = gtk_entry_new();
    gtk_editable_set_text(GTK_EDITABLE(body_entry),
                          "Notification delivered over GIO org.freedesktop.Notifications.");
    gtk_widget_set_hexpand(body_entry, TRUE);
    st->body_entry = GTK_EDITABLE(body_entry);

    const char* urgencies[] = {"Low", "Normal", "Critical", nullptr};
    GtkWidget* urgency_dd = gtk_drop_down_new_from_strings(urgencies);
    gtk_drop_down_set_selected(GTK_DROP_DOWN(urgency_dd), 1u);
    st->urgency_dropdown = GTK_DROP_DOWN(urgency_dd);

    GtkWidget* silent_cb = gtk_check_button_new_with_label("Silent (suppress sound)");
    st->silent_check = GTK_CHECK_BUTTON(silent_cb);

    gtk_grid_attach(GTK_GRID(grid), gtk_label_new("ID"), 0, 0, 1, 1);
    gtk_grid_attach(GTK_GRID(grid), id_entry, 1, 0, 1, 1);
    gtk_grid_attach(GTK_GRID(grid), gtk_label_new("Title"), 0, 1, 1, 1);
    gtk_grid_attach(GTK_GRID(grid), title_entry, 1, 1, 1, 1);
    gtk_grid_attach(GTK_GRID(grid), gtk_label_new("Body"), 0, 2, 1, 1);
    gtk_grid_attach(GTK_GRID(grid), body_entry, 1, 2, 1, 1);
    gtk_grid_attach(GTK_GRID(grid), gtk_label_new("Urgency"), 0, 3, 1, 1);
    gtk_grid_attach(GTK_GRID(grid), urgency_dd, 1, 3, 1, 1);
    gtk_grid_attach(GTK_GRID(grid), silent_cb, 1, 4, 1, 1);
    gtk_box_append(GTK_BOX(root), grid);

    GtkWidget* btn_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    auto add_btn = [&](const char* label, GCallback cb) {
      GtkWidget* btn = gtk_button_new_with_label(label);
      g_signal_connect(btn, "clicked", cb, st);
      gtk_box_append(GTK_BOX(btn_row), btn);
    };
    add_btn("Check Perm", G_CALLBACK(on_check_perm));
    add_btn("Show", G_CALLBACK(on_show));
    add_btn("Cancel", G_CALLBACK(on_cancel_one));
    add_btn("Cancel All", G_CALLBACK(on_cancel_all));
    add_btn("Poll Events", G_CALLBACK(on_poll_events));
    add_btn("Probe Invalid", G_CALLBACK(on_probe_invalid));
    gtk_box_append(GTK_BOX(root), btn_row);

    GtkWidget* scrolled = gtk_scrolled_window_new();
    gtk_widget_set_vexpand(scrolled, TRUE);
    GtkWidget* text_view = gtk_text_view_new();
    gtk_text_view_set_editable(GTK_TEXT_VIEW(text_view), FALSE);
    st->ui_log->buffer = gtk_text_view_get_buffer(GTK_TEXT_VIEW(text_view));
    st->ui_log->alive.store(true, std::memory_order_release);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(scrolled), text_view);
    gtk_box_append(GTK_BOX(root), scrolled);

    gtk_window_set_child(GTK_WINDOW(window), root);
    gtk_window_present(GTK_WINDOW(window));
  } catch (const std::exception& err) {
    try {
      std::cerr << "on_activate error: " << err.what() << "\n";
    } catch (...) {
    }
    if (window != nullptr) gtk_window_destroy(GTK_WINDOW(window));
  } catch (...) {
    try {
      std::cerr << "on_activate unknown error\n";
    } catch (...) {
    }
    if (window != nullptr) gtk_window_destroy(GTK_WINDOW(window));
  }
}

int run_gui(int argc, char** argv) {
  GuiState state{};
  GtkApplication* app =
      gtk_application_new("io.github.nativeview.notifications.linux", G_APPLICATION_NON_UNIQUE);
  g_signal_connect(app, "activate", G_CALLBACK(on_activate), &state);
  g_signal_connect(app, "shutdown", G_CALLBACK(on_app_shutdown), &state);
  const int rc = g_application_run(G_APPLICATION(app), argc, argv);
  on_app_shutdown(G_APPLICATION(app), &state);
  g_object_unref(app);
  return rc;
}

}  // namespace

int main(int argc, char** argv) {
  for (int i = 1; i < argc; ++i) {
    if (std::strcmp(argv[i], "--self-test") == 0) return run_self_test();
  }
  return run_gui(argc, argv);
}
