// Standalone GTK4 + GIO showcase for `nativeview-notifications`
// (`nv::notifications::linux_host::LinuxNotificationsHost`).
#include "showcase.hpp"

namespace {

using namespace nv_showcase;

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
  GtkEditable* image_entry = nullptr;
  uint32_t badge = 0u;
  uint64_t push_request = 0u;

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
    req.url = "showcase://orders/" + req.id;
    req.data = {nv::hybrid::NotificationDataEntry{"source", "linux-showcase"}};
    if (image_entry != nullptr) {
      if (const char* s = gtk_editable_get_text(image_entry); s != nullptr && s[0] != '\0') {
        req.attachments = {nv::hybrid::NotificationAttachment{
            s, nv::hybrid::NotificationAttachmentKind::Image, std::nullopt}};
      }
    }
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
    image_entry = nullptr;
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

void on_schedule(GtkButton*, gpointer data) noexcept {
  run_gui_action(static_cast<GuiState*>(data), "schedule", [](GuiState& st) {
    auto req = st.build_request_from_ui();
    req.trigger = nv::hybrid::NotificationTrigger{
        nv::hybrid::NotificationTriggerKind::DelaySeconds, 10, 0u, 0u, 0u, false, false};
    st.host->scheduleOrShow(kSurface, req);
    st.append_log("schedule(id=" + req.id + ", in 10 s) -> OK");
  });
}

void on_list(GtkButton*, gpointer data) noexcept {
  run_gui_action(static_cast<GuiState*>(data), "list", [](GuiState& st) {
    for (const auto& p : st.host->listPending(kSurface)) {
      st.append_log("  pending " + p.id + " at " + std::to_string(p.nextFireUnixMs.value_or(0)) +
                    (p.repeats ? " (repeats)" : ""));
    }
    for (const auto& id : st.host->listDelivered(kSurface)) st.append_log("  delivered " + id);
    st.append_log("list -> OK");
  });
}

void on_badge(GtkButton*, gpointer data) noexcept {
  run_gui_action(static_cast<GuiState*>(data), "setBadgeCount", [](GuiState& st) {
    st.badge = st.badge >= 9u ? 0u : st.badge + 1u;
    st.host->setBadgeCount(kSurface, st.badge > 0u ? std::optional<uint32_t>(st.badge) : std::nullopt);
    st.append_log("setBadgeCount(" + std::to_string(st.badge) + ") -> OK");
  });
}

void on_capabilities(GtkButton*, gpointer data) noexcept {
  run_gui_action(static_cast<GuiState*>(data), "capabilities", [](GuiState& st) {
    const auto c = st.host->capabilities(kSurface);
    st.append_log(std::string("capabilities -> scheduling=") + (c.supportsScheduling ? "1" : "0") +
                  " actions=" + std::to_string(c.maxActions) +
                  " attachments=" + (c.supportsAttachments ? "1" : "0") +
                  " badge=" + (c.supportsAppBadge ? "1" : "0") +
                  " portal=" + (c.supportsSandboxedPortal ? "1" : "0") +
                  " unifiedpush=" + (c.supportsRemotePush ? "1" : "0"));
  });
}

/// Logs from the GLib worker thread through the GTK main loop.
void log_async(const std::shared_ptr<UiLogSink>& ui_log, std::string line) {
  if (ui_log == nullptr || !ui_log->alive.load(std::memory_order_acquire)) return;
  auto* payload = new IdleLogPayload{ui_log, std::move(line)};
  g_idle_add_full(G_PRIORITY_DEFAULT_IDLE, on_idle_append_log, payload, destroy_idle_payload);
}

void on_register_push(GtkButton*, gpointer data) noexcept {
  run_gui_action(static_cast<GuiState*>(data), "registerPush", [](GuiState& st) {
    auto ui_log = st.ui_log;
    st.host->registerPush(kSurface, ++st.push_request, nv::hybrid::PushRegisterConfig{},
                          [ui_log](int32_t status, nv::hybrid::PushRegistration reg) {
                            log_async(ui_log, "registerPush -> status=" + std::to_string(status) +
                                                  (status == NV_MOD_OK ? " endpoint=" + reg.token
                                                                       : std::string()));
                          });
  });
}

void on_unregister_push(GtkButton*, gpointer data) noexcept {
  run_gui_action(static_cast<GuiState*>(data), "unregisterPush", [](GuiState& st) {
    auto ui_log = st.ui_log;
    st.host->unregisterPush(kSurface, ++st.push_request, [ui_log](int32_t status) {
      log_async(ui_log, "unregisterPush -> status=" + std::to_string(status));
    });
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
      if (ev.actionId.has_value()) line += " action=" + *ev.actionId;
      if (ev.url.has_value()) line += " url=" + *ev.url;
      for (const auto& e : ev.data) line += " " + e.key + "=" + e.value;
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
            "LinuxNotificationsHost: GTK4 UI + pure-C11 GIO D-Bus (freedesktop / portal)"));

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
    GtkWidget* image_entry = gtk_entry_new();
    gtk_entry_set_placeholder_text(GTK_ENTRY(image_entry), "file:///path/to/image.png (optional)");
    gtk_widget_set_hexpand(image_entry, TRUE);
    st->image_entry = GTK_EDITABLE(image_entry);
    gtk_grid_attach(GTK_GRID(grid), gtk_label_new("Image"), 0, 5, 1, 1);
    gtk_grid_attach(GTK_GRID(grid), image_entry, 1, 5, 1, 1);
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
    btn_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    add_btn("Schedule +10 s", G_CALLBACK(on_schedule));
    add_btn("List", G_CALLBACK(on_list));
    add_btn("Badge +1", G_CALLBACK(on_badge));
    add_btn("Capabilities", G_CALLBACK(on_capabilities));
    add_btn("Register Push", G_CALLBACK(on_register_push));
    add_btn("Unregister Push", G_CALLBACK(on_unregister_push));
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
